#[cfg(target_os = "linux")]
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/srv-desktop-64.png");
#[cfg(target_os = "linux")]
const APP_ICON_128_PNG: &[u8] = include_bytes!("../assets/srv-desktop-128.png");
#[cfg(target_os = "linux")]
const APP_ICON_SVG: &[u8] = include_bytes!("../assets/srv-desktop.svg");

/// Keeps the user's XDG hicolor icons in sync with the running binary so auto-updates
/// refresh GNOME/KDE/XFCE docks, Alt+Tab switchers, and app menus without reinstalling `.deb`.
#[cfg(target_os = "linux")]
fn sync_user_xdg_icons_once() {
    use std::path::PathBuf;
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Ok(home) = std::env::var("HOME") else {
            return;
        };
        let base = PathBuf::from(home.clone()).join(".local/share/icons/hicolor");
        let mut changed = false;
        for (rel, bytes) in [
            ("128x128/apps/srv-desktop.png", APP_ICON_128_PNG),
            ("scalable/apps/srv-desktop.svg", APP_ICON_SVG),
        ] {
            let dst = base.join(rel);
            if std::fs::read(&dst).ok().as_deref() == Some(bytes) {
                continue;
            }
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = dst.with_extension("tmp");
            if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &dst).is_ok() {
                changed = true;
            }
        }
        // Refresh any legacy user-local 512px/pixmap copies left by older install.sh runs
        // so XDG icon lookup never serves the pre-v0.9.14 square icon.
        for legacy in [
            base.join("512x512/apps/srv-desktop.png"),
            PathBuf::from(home).join(".local/share/pixmaps/srv-desktop.png"),
        ] {
            if legacy.is_file() && std::fs::read(&legacy).ok().as_deref() != Some(APP_ICON_128_PNG) {
                let tmp = legacy.with_extension("tmp");
                if std::fs::write(&tmp, APP_ICON_128_PNG).is_ok()
                    && std::fs::rename(&tmp, &legacy).is_ok()
                {
                    changed = true;
                }
            }
        }
        if changed {
            let _ = std::process::Command::new("gtk-update-icon-cache")
                .args(["-f", "-t"])
                .arg(&base)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    });
}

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
    let mut icon_data = Vec::new();
    if let Some(hi) = decode_net_wm_icon(APP_ICON_128_PNG) {
        icon_data.extend(hi);
    }
    if let Some(lo) = decode_net_wm_icon(APP_ICON_PNG) {
        icon_data.extend(lo);
    }
    if icon_data.is_empty() {
        return;
    }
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
                sync_user_xdg_icons_once();
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        sync_user_xdg_icons_once();
    });
}

#[cfg(not(target_os = "linux"))]
pub fn apply() {}

/// Pins our floating GPUI `WindowKind::PopUp` notification overlay window on X11 as an
/// `override_redirect` popup at the exact bottom-right physical coordinates `(target_w, target_h)`.
/// This guarantees tiling WMs and auto-maximize rules can never stretch the popup full-screen
/// (which caused compositors like Picom/KWin to blur and eat the entire desktop), keeps it
/// above all apps & workspaces, removes titlebar/borders, and prevents focus stealing.
#[cfg(target_os = "linux")]
pub fn configure_notification_overlay(target_w: u32, target_h: u32) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::properties::{WmSizeHints, WmSizeHintsSpecification};
    use x11rb::protocol::xproto::{
        AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt, EventMask,
        PropMode, StackMode, UnmapNotifyEvent, UNMAP_NOTIFY_EVENT,
    };
    use x11rb::wrapper::ConnectionExt as _;

    static OVERLAY_CFG_GEN: AtomicU64 = AtomicU64::new(0);
    let my_gen = OVERLAY_CFG_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let target_w = target_w.max(1);
    let target_h = target_h.max(1);
    let my_pid = std::process::id();

    struct OverlayAtoms {
        net_wm_pid: u32,
        net_wm_type: u32,
        type_notif: u32,
        net_wm_state: u32,
        state_above: u32,
        state_skip_taskbar: u32,
        state_skip_pager: u32,
        state_sticky: u32,
        motif_hints: u32,
        wm_hints: u32,
        net_client_list: u32,
        net_workarea: u32,
        kde_blur: Option<u32>,
    }

    fn intern(conn: &impl Connection, name: &[u8]) -> Option<u32> {
        conn.intern_atom(false, name)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
    }

    fn load_atoms(conn: &impl Connection) -> Option<OverlayAtoms> {
        Some(OverlayAtoms {
            net_wm_pid: intern(conn, b"_NET_WM_PID")?,
            net_wm_type: intern(conn, b"_NET_WM_WINDOW_TYPE")?,
            type_notif: intern(conn, b"_NET_WM_WINDOW_TYPE_NOTIFICATION")?,
            net_wm_state: intern(conn, b"_NET_WM_STATE")?,
            state_above: intern(conn, b"_NET_WM_STATE_ABOVE")?,
            state_skip_taskbar: intern(conn, b"_NET_WM_STATE_SKIP_TASKBAR")?,
            state_skip_pager: intern(conn, b"_NET_WM_STATE_SKIP_PAGER")?,
            state_sticky: intern(conn, b"_NET_WM_STATE_STICKY")?,
            motif_hints: intern(conn, b"_MOTIF_WM_HINTS")?,
            wm_hints: intern(conn, b"WM_HINTS")?,
            net_client_list: intern(conn, b"_NET_CLIENT_LIST")?,
            net_workarea: intern(conn, b"_NET_WORKAREA")?,
            kde_blur: intern(conn, b"_KDE_NET_WM_BLUR_BEHIND_REGION"),
        })
    }

    fn is_our_overlay(conn: &impl Connection, atoms: &OverlayAtoms, wid: u32, my_pid: u32) -> bool {
        let pid = conn
            .get_property(false, wid, atoms.net_wm_pid, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|p| p.value32().and_then(|mut it| it.next()));
        if pid != Some(my_pid) {
            return false;
        }
        let is_notif = conn
            .get_property(false, wid, atoms.net_wm_type, AtomEnum::ATOM, 0, 8)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|p| p.value32().map(|mut it| it.any(|a| a == atoms.type_notif)))
            .unwrap_or(false);
        if is_notif {
            return true;
        }
        conn.get_property(false, wid, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|p| {
                p.value
                    .windows(b"srv-desktop-notify".len())
                    .any(|w| w == b"srv-desktop-notify")
            })
            .unwrap_or(false)
    }

    fn find_overlay_windows(
        conn: &impl Connection,
        root: u32,
        atoms: &OverlayAtoms,
        my_pid: u32,
    ) -> Vec<u32> {
        use std::collections::VecDeque;

        let mut found = Vec::new();
        let mut visited = Vec::new();

        // BFS from root (direct children first: finds override_redirect & fresh windows immediately;
        // descends up to depth 3 if a reparenting WM wrapped the window in a frame).
        let mut queue: VecDeque<(u32, u8)> = VecDeque::from([(root, 0)]);
        while let Some((parent, depth)) = queue.pop_front() {
            if depth >= 3 {
                continue;
            }
            let Ok(Ok(tree)) = conn.query_tree(parent).map(|c| c.reply()) else {
                continue;
            };
            for wid in tree.children {
                if visited.contains(&wid) {
                    continue;
                }
                visited.push(wid);
                if is_our_overlay(conn, atoms, wid, my_pid) {
                    found.push(wid);
                } else if depth + 1 < 3 {
                    queue.push_back((wid, depth + 1));
                }
            }
            if !found.is_empty() {
                return found;
            }
        }

        // Fallback: check _NET_CLIENT_LIST in case a WM nested deeper than 3 frames.
        if let Ok(Ok(prop)) = conn
            .get_property(false, root, atoms.net_client_list, AtomEnum::WINDOW, 0, 4096)
            .map(|c| c.reply())
        {
            if let Some(iter) = prop.value32() {
                for wid in iter {
                    if !visited.contains(&wid) && is_our_overlay(conn, atoms, wid, my_pid) {
                        found.push(wid);
                    }
                }
            }
        }
        found
    }

    fn compute_target_pos(
        conn: &impl Connection,
        root: u32,
        atoms: &OverlayAtoms,
        screen_w: i32,
        screen_h: i32,
        target_w: u32,
        target_h: u32,
    ) -> (i32, i32) {
        let (area_x, area_y, area_r, area_b) = conn
            .get_property(false, root, atoms.net_workarea, AtomEnum::CARDINAL, 0, 4)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|p| {
                let mut it = p.value32()?;
                let wx = it.next()? as i32;
                let wy = it.next()? as i32;
                let ww = it.next()? as i32;
                let wh = it.next()? as i32;
                (ww > 0 && wh > 0).then_some((
                    wx.max(0),
                    wy.max(0),
                    (wx + ww).min(screen_w),
                    (wy + wh).min(screen_h),
                ))
            })
            .unwrap_or((0, 0, screen_w, (screen_h - 48).max(1)));
        let margin = 16;
        let x = (area_r - target_w as i32 - margin).max(area_x);
        let y = (area_b - target_h as i32 - margin).max(area_y);
        (x, y)
    }

    fn pin_window(
        conn: &impl Connection,
        root: u32,
        atoms: &OverlayAtoms,
        wid: u32,
        target_x: i32,
        target_y: i32,
        target_w: u32,
        target_h: u32,
        only_if_drifted: bool,
    ) {
        let already_or = conn
            .get_window_attributes(wid)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|a| a.override_redirect)
            .unwrap_or(false);
        let parent = conn
            .query_tree(wid)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|t| t.parent)
            .unwrap_or(root);

        if only_if_drifted && already_or && parent == root {
            if let Ok(Ok(geom)) = conn.get_geometry(wid).map(|c| c.reply()) {
                let pos_ok = (geom.x as i32 - target_x).abs() <= 2
                    && (geom.y as i32 - target_y).abs() <= 2;
                let size_ok = geom.width as u32 == target_w && geom.height as u32 == target_h;
                if pos_ok && size_ok {
                    return;
                }
            }
        }

        // 1. Lock ICCCM min_size == max_size == exact card dimensions so WMs can never stretch it.
        let mut size_hints = WmSizeHints::new();
        size_hints.position = Some((
            WmSizeHintsSpecification::ProgramSpecified,
            target_x,
            target_y,
        ));
        size_hints.size = Some((
            WmSizeHintsSpecification::ProgramSpecified,
            target_w as i32,
            target_h as i32,
        ));
        size_hints.min_size = Some((target_w as i32, target_h as i32));
        size_hints.max_size = Some((target_w as i32, target_h as i32));
        let _ = size_hints.set_normal_hints(conn, wid);

        // 2. Strip decorations, disable focus stealing, clear maximize/fullscreen, strip KDE blur.
        let _ = conn.change_property32(
            PropMode::REPLACE,
            wid,
            atoms.motif_hints,
            atoms.motif_hints,
            &[2, 0, 0, 0, 0],
        );
        let _ = conn.change_property32(
            PropMode::REPLACE,
            wid,
            atoms.wm_hints,
            atoms.wm_hints,
            &[1, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        let _ = conn.change_property32(
            PropMode::REPLACE,
            wid,
            atoms.net_wm_state,
            AtomEnum::ATOM,
            &[
                atoms.state_above,
                atoms.state_skip_taskbar,
                atoms.state_skip_pager,
                atoms.state_sticky,
            ],
        );
        if let Some(blur_atom) = atoms.kde_blur {
            let _ = conn.delete_property(wid, blur_atom);
        }

        // 3. Withdraw from WM management and re-map as an override_redirect popup directly on root.
        if !already_or || parent != root {
            let _ = conn.unmap_window(wid);
            let unmap_ev = UnmapNotifyEvent {
                response_type: UNMAP_NOTIFY_EVENT,
                sequence: 0,
                event: root,
                window: wid,
                from_configure: false,
            };
            let _ = conn.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                unmap_ev,
            );
            let _ = conn.change_window_attributes(
                wid,
                &ChangeWindowAttributesAux::new().override_redirect(1),
            );
            if parent != root {
                let _ = conn.reparent_window(wid, root, target_x as i16, target_y as i16);
            }
            let _ = conn.configure_window(
                wid,
                &ConfigureWindowAux::new()
                    .x(target_x)
                    .y(target_y)
                    .width(target_w)
                    .height(target_h)
                    .stack_mode(StackMode::ABOVE),
            );
            let _ = conn.map_window(wid);
        }

        // 4. Enforce exact physical bottom-right bounds & raise to top of stack.
        let _ = conn.configure_window(
            wid,
            &ConfigureWindowAux::new()
                .x(target_x)
                .y(target_y)
                .width(target_w)
                .height(target_h)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = conn.flush();
        let _ = conn.get_input_focus().ok().and_then(|c| c.reply().ok());
    }

    fn apply_pass(my_pid: u32, target_w: u32, target_h: u32, only_if_drifted: bool) -> bool {
        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return false;
        };
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let screen_w = screen.width_in_pixels as i32;
        let screen_h = screen.height_in_pixels as i32;
        let Some(atoms) = load_atoms(&conn) else {
            return false;
        };
        let (target_x, target_y) =
            compute_target_pos(&conn, root, &atoms, screen_w, screen_h, target_w, target_h);
        let windows = find_overlay_windows(&conn, root, &atoms, my_pid);
        for wid in &windows {
            pin_window(
                &conn,
                root,
                &atoms,
                *wid,
                target_x,
                target_y,
                target_w,
                target_h,
                only_if_drifted,
            );
        }
        !windows.is_empty()
    }

    // Immediate synchronous pass before GPUI draws frame 0 (eliminates full-screen flash).
    let pinned_now = apply_pass(my_pid, target_w, target_h, false);

    // Lightweight anti-race guard in case the WM processed GPUI's initial MapRequest slightly late.
    std::thread::spawn(move || {
        for (delay_ms, check_drift_only) in [(35, pinned_now), (140, true)] {
            std::thread::sleep(Duration::from_millis(delay_ms));
            if OVERLAY_CFG_GEN.load(Ordering::SeqCst) != my_gen {
                return;
            }
            let found = apply_pass(my_pid, target_w, target_h, check_drift_only);
            if !found && check_drift_only {
                return;
            }
        }
    });
}

/// Pins our floating GPUI `WindowKind::PopUp` notification overlay window always-on-top,
/// non-activating, and anchored at the exact bottom-right work-area position on Windows.
#[cfg(target_os = "windows")]
pub fn configure_notification_overlay(target_w: u32, target_h: u32) {
    let target_w = target_w.max(1) as i32;
    let target_h = target_h.max(1) as i32;
    std::thread::spawn(move || {
        use std::time::Duration;

        #[repr(C)]
        struct Rect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
            fn GetWindowLongW(hwnd: isize, n_index: i32) -> i32;
            fn SetWindowLongW(hwnd: isize, n_index: i32, dw_new_long: i32) -> i32;
            fn SystemParametersInfoW(
                ui_action: u32,
                ui_param: u32,
                pv_param: *mut Rect,
                f_win_ini: u32,
            ) -> i32;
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
        const SPI_GETWORKAREA: u32 = 0x0030;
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
                    let mut work = Rect {
                        left: 0,
                        top: 0,
                        right: 1920,
                        bottom: 1040,
                    };
                    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work, 0);
                    let margin = 16;
                    let x = (work.right - target_w - margin).max(work.left);
                    let y = (work.bottom - target_h - margin).max(work.top);
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        target_w,
                        target_h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn configure_notification_overlay(_target_w: u32, _target_h: u32) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn embedded_icon_decodes_to_net_wm_icon_argb() {
        let data = decode_net_wm_icon(APP_ICON_PNG).expect("decode embedded 64px png");
        assert_eq!(data[0], 64);
        assert_eq!(data[1], 64);
        assert_eq!(data.len(), 2 + 64 * 64);
        assert_eq!(data[2] >> 24, 0x00, "squircle corner must be transparent");
        let center = data[2 + 32 * 64 + 32];
        assert_eq!(center >> 24, 0xFF, "squircle center must be opaque");

        let hi = decode_net_wm_icon(APP_ICON_128_PNG).expect("decode embedded 128px png");
        assert_eq!(hi[0], 128);
        assert_eq!(hi[1], 128);
        assert_eq!(hi.len(), 2 + 128 * 128);
        assert_eq!(hi[2] >> 24, 0x00);
        assert_eq!(hi[2 + 64 * 128 + 64] >> 24, 0xFF);
    }

    #[test]
    fn configure_overlay_unmaximizes_reparented_x11_window_to_exact_card_bounds() {
        use x11rb::connection::Connection;
        use x11rb::properties::WmSizeHints;
        use x11rb::protocol::xproto::{
            AtomEnum, ConnectionExt, CreateWindowAux, MapState, PropMode, WindowClass,
        };
        use x11rb::wrapper::ConnectionExt as _;

        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            // Headless CI without DISPLAY: skip live X11 round-trip cleanly.
            return;
        };
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let sw = screen.width_in_pixels as u32;
        let sh = screen.height_in_pixels as u32;
        if sw < 640 || sh < 480 {
            return;
        }

        let atom = |name: &[u8]| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        let net_wm_pid = atom(b"_NET_WM_PID");
        let net_wm_type = atom(b"_NET_WM_WINDOW_TYPE");
        let type_notif = atom(b"_NET_WM_WINDOW_TYPE_NOTIFICATION");
        let net_workarea = atom(b"_NET_WORKAREA");
        let kde_blur = atom(b"_KDE_NET_WM_BLUR_BEHIND_REGION");

        // Simulate a 29px top panel via _NET_WORKAREA and a reparenting WM that maximized the popup.
        let _ = conn.change_property32(
            PropMode::REPLACE,
            root,
            net_workarea,
            AtomEnum::CARDINAL,
            &[0, 29, sw, sh - 29],
        );
        let wm_frame = conn.generate_id().unwrap();
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            wm_frame,
            root,
            0,
            29,
            sw as u16,
            (sh - 29) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )
        .unwrap();
        conn.map_window(wm_frame).unwrap();

        let wid = conn.generate_id().unwrap();
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            wid,
            wm_frame,
            0,
            0,
            sw as u16,
            (sh - 29) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )
        .unwrap();
        conn.change_property32(
            PropMode::REPLACE,
            wid,
            net_wm_pid,
            AtomEnum::CARDINAL,
            &[std::process::id()],
        )
        .unwrap();
        conn.change_property32(
            PropMode::REPLACE,
            wid,
            net_wm_type,
            AtomEnum::ATOM,
            &[type_notif],
        )
        .unwrap();
        conn.change_property32(PropMode::REPLACE, wid, kde_blur, AtomEnum::CARDINAL, &[0])
            .unwrap();
        conn.map_window(wid).unwrap();
        conn.flush().unwrap();
        let _ = conn.get_input_focus().unwrap().reply();

        let target_w = 382u32;
        let target_h = 92u32;
        configure_notification_overlay(target_w, target_h);

        let attrs = conn.get_window_attributes(wid).unwrap().reply().unwrap();
        let tree = conn.query_tree(wid).unwrap().reply().unwrap();
        let geom = conn.get_geometry(wid).unwrap().reply().unwrap();
        let hints = WmSizeHints::get_normal_hints(&conn, wid)
            .unwrap()
            .reply()
            .unwrap()
            .expect("WM_NORMAL_HINTS must be set");
        let blur_prop = conn
            .get_property(false, wid, kde_blur, AtomEnum::CARDINAL, 0, 8)
            .unwrap()
            .reply()
            .unwrap();

        assert!(attrs.override_redirect, "overlay must be override_redirect");
        assert_eq!(attrs.map_state, MapState::VIEWABLE, "overlay must remain mapped");
        assert_eq!(tree.parent, root, "overlay must be reparented back to root");
        assert_eq!(geom.width as u32, target_w);
        assert_eq!(geom.height as u32, target_h);
        assert_eq!(geom.x as i32, sw as i32 - target_w as i32 - 16);
        assert_eq!(geom.y as i32, sh as i32 - target_h as i32 - 16);
        assert_eq!(hints.min_size, Some((target_w as i32, target_h as i32)));
        assert_eq!(hints.max_size, Some((target_w as i32, target_h as i32)));
        assert!(blur_prop.value.is_empty(), "KDE blur hint must be removed");

        let _ = conn.destroy_window(wid);
        let _ = conn.destroy_window(wm_frame);
        let _ = conn.flush();
    }
}
