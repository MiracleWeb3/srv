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
        let Ok(net_wm_icon) = conn.intern_atom(false, b"_NET_WM_ICON").and_then(|c| Ok(c.reply())) else {
            return;
        };
        let Ok(net_wm_icon) = net_wm_icon else { return };
        let Ok(net_wm_pid) = conn.intern_atom(false, b"_NET_WM_PID").and_then(|c| Ok(c.reply())) else {
            return;
        };
        let Ok(net_wm_pid) = net_wm_pid else { return };
        let Ok(net_client_list) = conn.intern_atom(false, b"_NET_CLIENT_LIST").and_then(|c| Ok(c.reply())) else {
            return;
        };
        let Ok(net_client_list) = net_client_list else { return };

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
