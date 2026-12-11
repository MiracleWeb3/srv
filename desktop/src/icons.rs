use anyhow::Result;
use gpui::{px, svg, AssetSource, Rgba, SharedString, Styled, Svg};
use std::borrow::Cow;

/// Embedded SVG icon set: Recraft SRV interlocking S emblem, agent marks & VS Code Codicons.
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
        // Recraft SRV interlocking ribbon S mark (full monochrome)
        SRV_MARK => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none">
  <path fill="#000" d="M 162.6 141.6 L 206.9 141.7 C 205.9 143.5 204.8 145.2 203.7 147.0 C 202.4 149.0 201.2 151.0 199.9 153.0 C 198.2 155.7 196.6 158.4 194.9 161.1 C 193.3 163.6 191.7 166.2 190.1 168.8 C 188.9 170.6 187.8 172.4 186.7 174.3 C 185.0 177.1 183.2 179.8 181.5 182.5 C 180.0 184.8 178.7 187.1 177.2 189.4 C 175.5 192.0 173.2 194.2 170.5 195.8 C 167.3 197.5 164.2 198.4 160.6 198.4 C 160.3 198.4 160.1 198.4 159.9 198.4 C 152.3 198.4 144.7 198.4 137.0 198.4 C 126.4 198.4 115.8 198.4 105.2 198.4 C 89.2 198.4 73.2 198.4 57.2 198.4 C 55.2 198.4 53.2 198.4 51.2 198.5 C 51.7 197.6 52.2 196.7 52.7 195.8 C 55.1 191.9 57.6 188.0 60.0 184.1 C 61.1 182.2 62.2 180.4 63.3 178.6 C 67.0 172.7 73.1 169.2 80.1 169.1 C 81.9 169.1 83.6 169.1 85.3 169.1 C 104.2 169.1 123.1 169.1 142.0 169.1 C 146.8 169.1 151.6 169.0 156.4 169.1 L 169.8 147.7 L 162.6 141.6 z"/>
  <path fill="#000" d="M 49.2 114.1 C 49.7 113.1 50.4 112.2 51.0 111.2 C 53.6 106.9 56.4 102.6 59.0 98.3 C 60.6 95.6 62.3 93.0 64.0 90.4 C 65.0 88.6 66.1 86.9 67.2 85.2 C 69.1 82.1 71.0 79.0 72.9 76.0 C 74.9 72.9 76.7 69.7 78.7 66.7 C 82.2 61.2 88.6 57.5 95.1 57.4 C 95.7 57.4 96.2 57.4 96.7 57.4 C 105.0 57.4 113.2 57.4 121.5 57.4 C 147.4 57.4 173.4 57.5 199.3 57.4 C 201.2 57.4 203.2 57.3 205.1 57.4 C 205.1 57.4 204.9 57.7 204.9 57.7 C 204.5 58.4 204.0 59.1 203.6 59.7 C 200.2 65.0 197.0 70.4 193.7 75.8 C 193.2 76.4 192.8 77.1 192.4 77.7 C 188.5 83.3 182.6 86.5 175.8 86.6 C 172.1 86.7 168.5 86.6 164.8 86.6 C 143.2 86.6 121.5 86.6 99.8 86.6 L 86.3 108.3 C 87.3 109.1 87.8 109.5 88.9 110.4 C 90.4 111.6 91.8 112.9 93.4 114.1 L 49.2 114.1 z"/>
  <path fill="#000" d="M 102.4 101.3 C 103.2 101.3 104.0 101.4 104.8 101.4 C 116.0 101.4 127.3 101.3 138.5 101.3 C 140.9 101.3 143.3 101.2 145.7 101.3 C 146.7 101.3 147.7 101.4 148.8 101.6 C 151.9 102.1 153.7 103.3 156.4 105.1 C 159.3 106.9 162.1 108.9 165.0 110.8 C 168.8 113.3 172.7 115.7 176.4 118.3 C 182.4 122.4 188.6 126.3 194.7 130.4 C 196.9 131.8 199.1 133.2 201.3 134.7 C 201.6 134.9 201.8 135.1 202.1 135.3 C 201.6 135.3 201.1 135.3 200.5 135.3 C 190.0 135.3 179.5 135.4 169.0 135.3 C 164.2 135.3 159.4 135.4 154.6 135.3 C 154.3 135.3 154.1 135.2 153.9 135.1 C 152.8 134.4 151.7 133.6 150.6 132.9 C 145.3 129.5 140.1 126.1 134.8 122.7 C 132.6 121.2 130.3 119.7 128.0 118.2 C 125.1 116.3 122.2 114.4 119.4 112.5 C 115.9 110.2 112.4 107.9 108.8 105.6 C 106.8 104.3 104.7 102.9 102.7 101.5 C 102.7 101.5 102.4 101.3 102.4 101.3 z"/>
  <path fill="#000" d="M 53.7 120.5 C 54.0 120.5 54.4 120.5 54.7 120.5 C 66.3 120.5 77.9 120.5 89.4 120.5 C 93.3 120.5 97.1 120.4 101.0 120.5 C 101.4 120.5 101.6 120.5 102.0 120.8 C 102.5 121.1 103.0 121.5 103.6 121.8 C 107.5 124.4 111.4 127.1 115.4 129.6 C 117.8 131.2 120.2 132.9 122.7 134.5 C 125.1 136.0 127.4 137.5 129.7 139.1 C 129.7 139.1 130.1 139.4 130.1 139.4 C 134.4 142.1 138.6 144.8 142.8 147.5 C 145.0 149.0 147.3 150.3 149.5 151.8 C 150.8 152.6 152.1 153.4 153.3 154.3 C 151.6 154.4 150.0 154.4 148.3 154.4 C 141.0 154.4 133.8 154.4 126.6 154.4 C 121.2 154.4 115.9 154.5 110.6 154.4 C 105.5 154.3 103.0 152.8 98.9 150.1 C 95.5 147.9 92.2 145.8 88.8 143.5 C 85.2 141.2 81.6 138.9 78.0 136.5 C 75.9 135.0 73.7 133.7 71.5 132.2 C 67.1 129.2 62.5 126.3 58.1 123.4 C 56.6 122.4 55.2 121.5 53.7 120.5 z"/>
</svg>"##,
        ),
        // Two-tone Recraft SRV emblem — upper accent ribbons
        SRV_MARK_UPPER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none">
  <path fill="#000" d="M 49.2 114.1 C 49.7 113.1 50.4 112.2 51.0 111.2 C 53.6 106.9 56.4 102.6 59.0 98.3 C 60.6 95.6 62.3 93.0 64.0 90.4 C 65.0 88.6 66.1 86.9 67.2 85.2 C 69.1 82.1 71.0 79.0 72.9 76.0 C 74.9 72.9 76.7 69.7 78.7 66.7 C 82.2 61.2 88.6 57.5 95.1 57.4 C 95.7 57.4 96.2 57.4 96.7 57.4 C 105.0 57.4 113.2 57.4 121.5 57.4 C 147.4 57.4 173.4 57.5 199.3 57.4 C 201.2 57.4 203.2 57.3 205.1 57.4 C 205.1 57.4 204.9 57.7 204.9 57.7 C 204.5 58.4 204.0 59.1 203.6 59.7 C 200.2 65.0 197.0 70.4 193.7 75.8 C 193.2 76.4 192.8 77.1 192.4 77.7 C 188.5 83.3 182.6 86.5 175.8 86.6 C 172.1 86.7 168.5 86.6 164.8 86.6 C 143.2 86.6 121.5 86.6 99.8 86.6 L 86.3 108.3 C 87.3 109.1 87.8 109.5 88.9 110.4 C 90.4 111.6 91.8 112.9 93.4 114.1 L 49.2 114.1 z"/>
  <path fill="#000" d="M 53.7 120.5 C 54.0 120.5 54.4 120.5 54.7 120.5 C 66.3 120.5 77.9 120.5 89.4 120.5 C 93.3 120.5 97.1 120.4 101.0 120.5 C 101.4 120.5 101.6 120.5 102.0 120.8 C 102.5 121.1 103.0 121.5 103.6 121.8 C 107.5 124.4 111.4 127.1 115.4 129.6 C 117.8 131.2 120.2 132.9 122.7 134.5 C 125.1 136.0 127.4 137.5 129.7 139.1 C 129.7 139.1 130.1 139.4 130.1 139.4 C 134.4 142.1 138.6 144.8 142.8 147.5 C 145.0 149.0 147.3 150.3 149.5 151.8 C 150.8 152.6 152.1 153.4 153.3 154.3 C 151.6 154.4 150.0 154.4 148.3 154.4 C 141.0 154.4 133.8 154.4 126.6 154.4 C 121.2 154.4 115.9 154.5 110.6 154.4 C 105.5 154.3 103.0 152.8 98.9 150.1 C 95.5 147.9 92.2 145.8 88.8 143.5 C 85.2 141.2 81.6 138.9 78.0 136.5 C 75.9 135.0 73.7 133.7 71.5 132.2 C 67.1 129.2 62.5 126.3 58.1 123.4 C 56.6 122.4 55.2 121.5 53.7 120.5 z"/>
</svg>"##,
        ),
        // Two-tone Recraft SRV emblem — lower ivory ribbons
        SRV_MARK_LOWER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none">
  <path fill="#000" d="M 162.6 141.6 L 206.9 141.7 C 205.9 143.5 204.8 145.2 203.7 147.0 C 202.4 149.0 201.2 151.0 199.9 153.0 C 198.2 155.7 196.6 158.4 194.9 161.1 C 193.3 163.6 191.7 166.2 190.1 168.8 C 188.9 170.6 187.8 172.4 186.7 174.3 C 185.0 177.1 183.2 179.8 181.5 182.5 C 180.0 184.8 178.7 187.1 177.2 189.4 C 175.5 192.0 173.2 194.2 170.5 195.8 C 167.3 197.5 164.2 198.4 160.6 198.4 C 160.3 198.4 160.1 198.4 159.9 198.4 C 152.3 198.4 144.7 198.4 137.0 198.4 C 126.4 198.4 115.8 198.4 105.2 198.4 C 89.2 198.4 73.2 198.4 57.2 198.4 C 55.2 198.4 53.2 198.4 51.2 198.5 C 51.7 197.6 52.2 196.7 52.7 195.8 C 55.1 191.9 57.6 188.0 60.0 184.1 C 61.1 182.2 62.2 180.4 63.3 178.6 C 67.0 172.7 73.1 169.2 80.1 169.1 C 81.9 169.1 83.6 169.1 85.3 169.1 C 104.2 169.1 123.1 169.1 142.0 169.1 C 146.8 169.1 151.6 169.0 156.4 169.1 L 169.8 147.7 L 162.6 141.6 z"/>
  <path fill="#000" d="M 102.4 101.3 C 103.2 101.3 104.0 101.4 104.8 101.4 C 116.0 101.4 127.3 101.3 138.5 101.3 C 140.9 101.3 143.3 101.2 145.7 101.3 C 146.7 101.3 147.7 101.4 148.8 101.6 C 151.9 102.1 153.7 103.3 156.4 105.1 C 159.3 106.9 162.1 108.9 165.0 110.8 C 168.8 113.3 172.7 115.7 176.4 118.3 C 182.4 122.4 188.6 126.3 194.7 130.4 C 196.9 131.8 199.1 133.2 201.3 134.7 C 201.6 134.9 201.8 135.1 202.1 135.3 C 201.6 135.3 201.1 135.3 200.5 135.3 C 190.0 135.3 179.5 135.4 169.0 135.3 C 164.2 135.3 159.4 135.4 154.6 135.3 C 154.3 135.3 154.1 135.2 153.9 135.1 C 152.8 134.4 151.7 133.6 150.6 132.9 C 145.3 129.5 140.1 126.1 134.8 122.7 C 132.6 121.2 130.3 119.7 128.0 118.2 C 125.1 116.3 122.2 114.4 119.4 112.5 C 115.9 110.2 112.4 107.9 108.8 105.6 C 106.8 104.3 104.7 102.9 102.7 101.5 C 102.7 101.5 102.4 101.3 102.4 101.3 z"/>
</svg>"##,
        ),
        // Agent: Claude (official Anthropic spark mark)
        AGENT_CLAUDE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889Z"/>
</svg>"##,
        ),
        // Agent: Codex / OpenAI (official blossom knot mark)
        AGENT_CODEX => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"/>
</svg>"##,
        ),
        // Agent: Agy / Google Antigravity (official levitating arch mark)
        AGENT_AGY => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M12.006 3.02q1.736-.02 2.682 1.303q.945 1.323 1.648 2.985q.612 1.46 1.212 3.288q.6 1.829 1.256 3.683q.65 1.779 1.387 3.342q.736 1.564 1.703 2.643q.123.148.118.323t-.13.284q-.142.129-.31.135t-.31-.117q-1.745-1.627-2.933-3.434q-1.189-1.807-2.296-3.02q-.85-.95-1.823-1.51q-.972-.56-2.204-.54q-1.233-.02-2.205.54t-1.822 1.51q-1.108 1.213-2.296 3.02T2.75 20.889q-.14.123-.31.117t-.311-.135q-.123-.11-.129-.284t.117-.323q.967-1.06 1.704-2.633t1.387-3.352q.655-1.854 1.255-3.683t1.212-3.288q.704-1.662 1.649-2.985t2.682-1.304Z"/>
</svg>"##,
        ),
        // Agent: Gemini (official 4-point smooth star)
        AGENT_GEMINI => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M11.04 19.32Q12 21.51 12 24q0-2.49.93-4.68.96-2.19 2.58-3.81t3.81-2.55Q21.51 12 24 12q-2.49 0-4.68-.93a12.3 12.3 0 0 1-3.81-2.58 12.3 12.3 0 0 1-2.58-3.81Q12 2.49 12 0q0 2.49-.96 4.68-.93 2.19-2.55 3.81a12.3 12.3 0 0 1-3.81 2.58A12.3 12.3 0 0 1 0 12q2.49 0 4.68.93c2.19.96 3.81 2.58 3.81 3.81t2.55 3.58Z"/>
</svg>"##,
        ),
        // Agent: OpenCode (official bold frame mark)
        AGENT_OPENCODE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M16 6H8v12h8V6zm4 16H4V2h16v20z"/>
</svg>"##,
        ),
        // Agent: Pi glyph
        AGENT_PI => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M2.5 3.5h11V5h-2.4v6.1c0 .7.4 1.1 1 1.1h.9v1.4h-1.2c-1.5 0-2.3-.9-2.3-2.5V5H6.6v8.5H5V5H2.5V3.5z"/>
</svg>"##,
        ),
        // Agent: generic hex terminal badge
        AGENT_GENERIC => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 1.4l5.8 3.3v6.6L8 14.6 2.2 11.3V4.7L8 1.4zm0 1.6L3.6 5.5v5L8 13l4.4-2.5v-5L8 3z"/>
  <path d="M5.5 7.25h5v1.5h-5z"/>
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
