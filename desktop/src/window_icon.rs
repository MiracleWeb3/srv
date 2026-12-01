#[cfg(target_os = "linux")]
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/srv-desktop-64.png");

/// Decodes a PNG image into the EWMH `_NET_WM_ICON` CARDINAL array:
/// `[width, height, argb0, argb1, ...]`.
#[cfg(target_os = "linux")]
fn decode_net_wm_icon(png_bytes: &[u8]) -> Option<Vec<u32>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.width == 0 || info.height == 0 {
        return None;
    }
    let pixel_count = (info.width as usize).checked_mul(info.height as usize)?;
    let bytes = &buf[..pixel_count * 4];
    let mut out = Vec::with_capacity(2 + pixel_count);
    out.push(info.width);
    out.push(info.height);
    for px in bytes.chunks_exact(4) {
        let (r, g, b, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
        out.push((a << 24) | (r << 16) | (g << 8) | b);
    }
    Some(out)
}

/// Applies the native `_NET_WM_ICON` property on Linux X11 windows belonging to this
/// process. Runs off the UI thread because GPUI 0.2.2's X11 `HasWindowHandle` is
/// `unimplemented!()`, while GPUI sets `_NET_WM_PID` on every created X11 window.
/// No-op on Wayland, Windows (GPUI loads Resource ID 1), and macOS (`SRV.app`).
#[cfg(target_os = "linux")]
pub fn apply() {
    let Some(icon_data) = decode_net_wm_icon(APP_ICON_PNG) else {
        return;
    };
    let my_pid = std::process::id();
    std::thread::spawn(move || {
        use std::time::Duration;
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
        use x11rb::wrapper::ConnectionExt as _;

        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return;
        };
        let root = conn.setup().roots[screen_num].root;
        let Ok(Ok(net_wm_icon)) = conn.intern_atom(false, b"_NET_WM_ICON").map(|c| c.reply()) else {
            return;
        };
        let Ok(Ok(net_wm_pid)) = conn.intern_atom(false, b"_NET_WM_PID").map(|c| c.reply()) else {
            return;
        };
        let Ok(Ok(net_client_list)) = conn
            .intern_atom(false, b"_NET_CLIENT_LIST")
            .map(|c| c.reply())
        else {
            return;
        };

        let mut applied = false;
        for _ in 0..30 {
            let mut candidates: Vec<u32> = Vec::new();
            if let Ok(Ok(prop)) = conn
                .get_property(false, root, net_client_list.atom, AtomEnum::WINDOW, 0, 4096)
                .map(|c| c.reply())
            {
                if let Some(iter) = prop.value32() {
                    candidates.extend(iter);
                }
            }
            if let Ok(Ok(tree)) = conn.query_tree(root).map(|c| c.reply()) {
                for w in tree.children {
                    if !candidates.contains(&w) {
                        candidates.push(w);
                    }
                }
            }

            for wid in candidates {
                let Ok(Ok(prop)) = conn
                    .get_property(false, wid, net_wm_pid.atom, AtomEnum::CARDINAL, 0, 1)
                    .map(|c| c.reply())
                else {
                    continue;
                };
                let pid = prop.value32().and_then(|mut it| it.next());
                if pid == Some(my_pid) {
                    let _ = conn.change_property32(
                        PropMode::REPLACE,
                        wid,
                        net_wm_icon.atom,
                        AtomEnum::CARDINAL,
                        &icon_data,
                    );
                    let _ = conn.flush();
                    applied = true;
                }
            }
            if applied {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn apply() {}

/// Configures our floating GPUI `WindowKind::PopUp` notification overlay window on X11 so it
/// floats always-on-top over all apps & workspaces, has zero titlebar/decorations, stays out of
/// the taskbar/Alt-Tab, and never steals keyboard focus.
#[cfg(target_os = "linux")]
pub fn configure_notification_overlay() {
    let my_pid = std::process::id();
    std::thread::spawn(move || {
        use std::time::Duration;
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, PropMode,
        };
        use x11rb::wrapper::ConnectionExt as _;

        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return;
        };
        let root = conn.setup().roots[screen_num].root;

        let atom = |name: &[u8]| -> Option<u32> {
            conn.intern_atom(false, name)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.atom)
        };

        let (
            Some(net_wm_pid),
            Some(net_wm_type),
            Some(type_notif),
            Some(net_wm_state),
            Some(state_above),
            Some(state_skip_taskbar),
            Some(state_skip_pager),
            Some(state_sticky),
            Some(motif_hints),
            Some(wm_hints),
            Some(net_client_list),
        ) = (
            atom(b"_NET_WM_PID"),
            atom(b"_NET_WM_WINDOW_TYPE"),
            atom(b"_NET_WM_WINDOW_TYPE_NOTIFICATION"),
            atom(b"_NET_WM_STATE"),
            atom(b"_NET_WM_STATE_ABOVE"),
            atom(b"_NET_WM_STATE_SKIP_TASKBAR"),
            atom(b"_NET_WM_STATE_SKIP_PAGER"),
            atom(b"_NET_WM_STATE_STICKY"),
            atom(b"_MOTIF_WM_HINTS"),
            atom(b"WM_HINTS"),
            atom(b"_NET_CLIENT_LIST"),
        )
        else {
            return;
        };

        for _ in 0..25 {
            let mut candidates: Vec<u32> = Vec::new();
            if let Ok(Ok(tree)) = conn.query_tree(root).map(|c| c.reply()) {
                candidates.extend(tree.children);
            }
            if let Ok(Ok(prop)) = conn
                .get_property(false, root, net_client_list, AtomEnum::WINDOW, 0, 4096)
                .map(|c| c.reply())
            {
                if let Some(iter) = prop.value32() {
                    for w in iter {
                        if !candidates.contains(&w) {
                            candidates.push(w);
                        }
                    }
                }
            }

            let mut configured = false;
            for wid in candidates {
                let pid = conn
                    .get_property(false, wid, net_wm_pid, AtomEnum::CARDINAL, 0, 1)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|p| p.value32().and_then(|mut it| it.next()));
                if pid != Some(my_pid) {
                    continue;
                }
                let is_notif = conn
                    .get_property(false, wid, net_wm_type, AtomEnum::ATOM, 0, 8)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|p| p.value32().map(|mut it| it.any(|a| a == type_notif)))
                    .unwrap_or(false);
                if !is_notif {
                    continue;
                }

                // 1. Strip any WM titlebar/borders via Motif hints.
                let _ = conn.change_property32(
                    PropMode::REPLACE,
                    wid,
                    motif_hints,
                    motif_hints,
                    &[2, 0, 0, 0, 0],
                );
                // 2. Mark non-focus-stealing via ICCCM WM_HINTS (InputHint=1, input=0).
                let _ = conn.change_property32(
                    PropMode::REPLACE,
                    wid,
                    wm_hints,
                    wm_hints,
                    &[1, 0, 0, 0, 0, 0, 0, 0, 0],
                );
                // 3. Pin always-on-top, sticky across workspaces, skip taskbar & pager.
                let states = [
                    state_above,
                    state_skip_taskbar,
                    state_skip_pager,
                    state_sticky,
                ];
                let _ = conn.change_property32(
                    PropMode::REPLACE,
                    wid,
                    net_wm_state,
                    AtomEnum::ATOM,
                    &states,
                );
                // Send EWMH _NET_WM_STATE_ADD messages so running WMs apply immediately.
                for pair in [
                    [1, state_above, state_sticky, 2, 0],
                    [1, state_skip_taskbar, state_skip_pager, 2, 0],
                ] {
                    let msg = ClientMessageEvent::new(32, wid, net_wm_state, pair);
                    let _ = conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        msg,
                    );
                }
                let _ = conn.flush();
                configured = true;
            }
            if configured {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// Pins our floating GPUI `WindowKind::PopUp` notification overlay window always-on-top and
/// non-activating on Windows without any extra crate dependencies.
#[cfg(target_os = "windows")]
pub fn configure_notification_overlay() {
    std::thread::spawn(move || {
        use std::time::Duration;

        #[link(name = "user32")]
        extern "system" {
            fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
            fn GetWindowLongW(hwnd: isize, n_index: i32) -> i32;
            fn SetWindowLongW(hwnd: isize, n_index: i32, dw_new_long: i32) -> i32;
            fn SetWindowPos(
                hwnd: isize,
                hwnd_insert_after: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                u_flags: u32,
            ) -> i32;
        }

        const GWL_EXSTYLE: i32 = -20;
        const WS_EX_TOPMOST: i32 = 0x0000_0008;
        const WS_EX_TOOLWINDOW: i32 = 0x0000_0080;
        const WS_EX_NOACTIVATE: i32 = 0x0800_0000;
        const HWND_TOPMOST: isize = -1;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const SWP_SHOWWINDOW: u32 = 0x0040;

        let title: Vec<u16> = "SRV Notification\0".encode_utf16().collect();
        for _ in 0..20 {
            let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
            if hwnd != 0 {
                unsafe {
                    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                    SetWindowLongW(
                        hwnd,
                        GWL_EXSTYLE,
                        ex | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    );
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn configure_notification_overlay() {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn embedded_icon_decodes_to_net_wm_icon_argb() {
        let data = decode_net_wm_icon(APP_ICON_PNG).expect("decode embedded png");
        assert_eq!(data[0], 64);
        assert_eq!(data[1], 64);
        assert_eq!(data.len(), 2 + 64 * 64);
        let center = data[2 + 32 * 64 + 32];
        assert_eq!(center >> 24, 0xFF);
    }
}
