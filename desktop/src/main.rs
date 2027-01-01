#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod client;
mod config;
mod glados_catalog;
mod icons;
mod motion;
mod music;
mod notifications;
mod settings;
mod sound_packs;
mod terminal;
mod theme;
mod transfer;
mod updater;
mod views;
mod window_icon;

use gpui::{
    actions, point, px, size, AnyWindowHandle, App, AppContext, Application, Bounds, KeyBinding,
    Menu, MenuItem, OsAction, SharedString, SystemMenuType, TitlebarOptions, WindowBounds,
    WindowHandle, WindowOptions,
};
use std::sync::Arc;
use views::onboard::OnboardTab;
use views::settings_view::SettingsTab;
use views::workspace::{ViewMode, Workspace};

actions!(
    srv,
    [
        AboutApp,
        OpenSettings,
        CheckUpdates,
        HideApp,
        HideOthers,
        ShowAll,
        QuitApp,
        NewSession,
        AddServer,
        CloseTab,
        CloseWindow,
        EditUndo,
        EditRedo,
        EditCut,
        EditCopy,
        EditPaste,
        EditSelectAll,
        ToggleSidebar,
        CommandPalette,
        ToggleMissionControl,
        ToggleSplit,
        ToggleComposer,
        RemoteBrowser,
        ToggleAccess,
        ToggleArcade,
        ToggleFullScreen,
        MinimizeWindow,
        ZoomWindow,
        ShowShortcuts,
        OpenReleases,
    ]
);

/// Unified native macOS transparent titlebar with centered traffic lights; standard titlebar elsewhere.
pub(crate) fn window_titlebar_options(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: cfg!(target_os = "macos"),
        traffic_light_position: cfg!(target_os = "macos").then_some(point(px(14.0), px(12.0))),
    }
}

/// Rebuilds the OS menu bar so toggle items ("Show/Hide Sidebar", "Enter/Exit Full Screen")
/// dynamically reflect live window state (HIG `the-menu-bar.md`).
pub(crate) fn update_native_menus(sidebar_open: bool, is_fullscreen: bool, cx: &mut App) {
    let sidebar_label = if sidebar_open {
        "Hide Sidebar"
    } else {
        "Show Sidebar"
    };
    let fullscreen_label = if is_fullscreen {
        "Exit Full Screen"
    } else {
        "Enter Full Screen"
    };
    cx.set_menus(vec![
        Menu {
            name: "SRV".into(),
            items: vec![
                MenuItem::action("About SRV", AboutApp),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::action("Check for Updates…", CheckUpdates),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide SRV", HideApp),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit SRV", QuitApp),
            ],
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Session…", NewSession),
                MenuItem::action("Add Server…", AddServer),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseTab),
                MenuItem::action("Close Window", CloseWindow),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", EditUndo, OsAction::Undo),
                MenuItem::os_action("Redo", EditRedo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", EditCut, OsAction::Cut),
                MenuItem::os_action("Copy", EditCopy, OsAction::Copy),
                MenuItem::os_action("Paste", EditPaste, OsAction::Paste),
                MenuItem::os_action("Select All", EditSelectAll, OsAction::SelectAll),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action(sidebar_label, ToggleSidebar),
                MenuItem::action("Command Palette…", CommandPalette),
                MenuItem::action("Agent Mission Control", ToggleMissionControl),
                MenuItem::action("Toggle Split View", ToggleSplit),
                MenuItem::action("Toggle Prompt Composer", ToggleComposer),
                MenuItem::action("Remote Browser", RemoteBrowser),
                MenuItem::separator(),
                MenuItem::action("Access Control", ToggleAccess),
                MenuItem::action("Arcade", ToggleArcade),
                MenuItem::separator(),
                MenuItem::action(fullscreen_label, ToggleFullScreen),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Minimize", MinimizeWindow),
                MenuItem::action("Zoom", ZoomWindow),
            ],
        },
        Menu {
            name: "Help".into(),
            items: vec![
                MenuItem::action("Keyboard Shortcuts", ShowShortcuts),
                MenuItem::separator(),
                MenuItem::action("SRV Releases & Documentation", OpenReleases),
            ],
        },
    ]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn configure_linux_allocator() {
    // Limit glibc per-thread arenas and return >=128 KiB transient allocations (WS snapshots,
    // image previews, JSON frames) directly to the OS via munmap instead of hoarding RSS.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }
}

pub fn trim_process_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // Return unused pages across all libSystem malloc zones back to macOS VM.
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

fn register_native_menus(main_win: WindowHandle<Workspace>, cx: &mut App) {
    // Standard macOS / cross-platform menu bar (HIG the-menu-bar.md & settings.md).
    cx.bind_keys([
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-n", NewSession, None),
        KeyBinding::new("cmd-shift-n", NewSession, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-z", EditUndo, None),
        KeyBinding::new("cmd-shift-z", EditRedo, None),
        KeyBinding::new("cmd-x", EditCut, None),
        KeyBinding::new("cmd-c", EditCopy, None),
        KeyBinding::new("cmd-v", EditPaste, None),
        KeyBinding::new("cmd-a", EditSelectAll, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-shift-b", ToggleSidebar, None),
        KeyBinding::new("cmd-shift-p", CommandPalette, None),
        KeyBinding::new("cmd-k", CommandPalette, None),
        KeyBinding::new("cmd-shift-g", ToggleMissionControl, None),
        KeyBinding::new("cmd-\\", ToggleSplit, None),
        KeyBinding::new("cmd-shift-m", ToggleComposer, None),
        KeyBinding::new("cmd-shift-u", RemoteBrowser, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("cmd-shift-/", ShowShortcuts, None),
    ]);

    cx.on_action(|_: &QuitApp, cx: &mut App| cx.quit());
    cx.on_action(|_: &HideApp, cx: &mut App| cx.hide());
    cx.on_action(|_: &HideOthers, cx: &mut App| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx: &mut App| cx.unhide_other_apps());

    let w = main_win;
    cx.on_action(move |_: &AboutApp, cx: &mut App| {
        let _ = w.update(cx, |ws, _, cx| {
            ws.open_settings_window(Some(SettingsTab::Updates), cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &OpenSettings, cx: &mut App| {
        let _ = w.update(cx, |ws, _, cx| {
            ws.open_settings_window(None, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &CheckUpdates, cx: &mut App| {
        let _ = w.update(cx, |ws, _, cx| {
            ws.open_settings_window(Some(SettingsTab::Updates), cx);
            ws.trigger_update_check(cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &NewSession, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_new_session(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &AddServer, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_open_onboard(OnboardTab::Ssh, window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &CloseTab, cx: &mut App| {
        let Some(active) = cx.active_window() else {
            return;
        };
        let main_any: AnyWindowHandle = w.into();
        if active != main_any {
            if let Ok(ws_ent) = w.update(cx, |_, _, cx| cx.entity()) {
                let _ = active.update(cx, |root_view, secondary_window, cx| {
                    let closed_browser_tab = root_view
                        .downcast::<views::browser_window::BrowserWindow>()
                        .is_ok_and(|bw_ent| bw_ent.update(cx, |bw, _| bw.try_close_active_tab()));
                    if closed_browser_tab {
                        return;
                    }
                    ws_ent.update(cx, |ws, cx| {
                        ws.menu_close_active_secondary(secondary_window, cx);
                    });
                });
            }
            return;
        }
        let _ = w.update(cx, |ws, window, cx| {
            ws.menu_close_tab(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &CloseWindow, cx: &mut App| {
        let Some(active) = cx.active_window() else {
            return;
        };
        let main_any: AnyWindowHandle = w.into();
        if active != main_any {
            if let Ok(ws_ent) = w.update(cx, |_, _, cx| cx.entity()) {
                let _ = active.update(cx, |_, secondary_window, cx| {
                    ws_ent.update(cx, |ws, cx| {
                        ws.menu_close_window_secondary(secondary_window, cx);
                    });
                });
            }
            return;
        }
        let _ = w.update(cx, |ws, window, cx| {
            ws.menu_close_main_window(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleSidebar, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| ws.menu_toggle_sidebar(window, cx));
    });
    let w = main_win;
    cx.on_action(move |_: &CommandPalette, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_open_palette(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleMissionControl, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_toggle_mission_control(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleSplit, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| ws.menu_toggle_split(window, cx));
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleComposer, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_toggle_composer(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &RemoteBrowser, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| ws.menu_toggle_browser(window, cx));
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleAccess, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_toggle_view_mode(ViewMode::Access, window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleArcade, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_toggle_view_mode(ViewMode::Arcade, window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &ToggleFullScreen, cx: &mut App| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, window, _| window.toggle_fullscreen());
        }
        // Sync menu from live window.is_fullscreen(); Workspace::render also catches async macOS transitions.
        let _ = w.update(cx, |ws, window, cx| {
            ws.sync_native_menu_fullscreen(window.is_fullscreen(), cx);
            cx.notify();
        });
    });
    cx.on_action(|_: &MinimizeWindow, cx: &mut App| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &ZoomWindow, cx: &mut App| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, window, _| window.zoom_window());
        }
    });
    let w = main_win;
    cx.on_action(move |_: &ShowShortcuts, cx: &mut App| {
        let _ = w.update(cx, |ws, window, cx| {
            window.activate_window();
            ws.menu_show_shortcuts(window, cx);
        });
    });
    let w = main_win;
    cx.on_action(move |_: &OpenReleases, cx: &mut App| {
        let _ = w.update(cx, |ws, _, cx| ws.menu_open_releases(cx));
    });

    let (sidebar_open, is_fullscreen) = main_win
        .update(cx, |ws, window, _| {
            (ws.is_sidebar_open(), window.is_fullscreen())
        })
        .unwrap_or((true, false));
    update_native_menus(sidebar_open, is_fullscreen, cx);
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DeepLinkIpcEndpoint {
    port: u16,
    secret: String,
    pid: u32,
}

fn deep_link_ipc_path() -> std::path::PathBuf {
    config::default_config_dir().join("desktop-ipc.json")
}

fn random_ipc_secret() -> String {
    use sha2::{Digest, Sha256};
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.update(d.as_nanos().to_le_bytes());
    }
    for i in 0..4u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        hasher.update(h.finish().to_le_bytes());
    }
    hex::encode(&hasher.finalize()[..16])
}

/// Forwards a `srv://` or invite URL to an already-running `srv-desktop` instance on localhost,
/// returning `true` when delivered so the helper process can exit cleanly without spawning a
/// duplicate desktop window.
fn forward_deep_link_to_endpoint(ep: &DeepLinkIpcEndpoint, url: &str) -> bool {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;

    if ep.port == 0 || ep.secret.is_empty() {
        return false;
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port));
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let clean_url = url.trim().replace(['\r', '\n'], "");
    if write!(stream, "{} {}\n", ep.secret, clean_url).is_err() || stream.flush().is_err() {
        return false;
    }
    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut line).is_ok() && line.trim() == "OK"
}

fn try_forward_deep_link_to_running_instance(url: &str) -> bool {
    let raw = match std::fs::read_to_string(deep_link_ipc_path()) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let ep: DeepLinkIpcEndpoint = match serde_json::from_str(&raw) {
        Ok(e) => e,
        Err(_) => return false,
    };
    if ep.pid == std::process::id() {
        return false;
    }
    forward_deep_link_to_endpoint(&ep, url)
}

fn bind_deep_link_ipc_listener(
    url_tx: tokio::sync::mpsc::UnboundedSender<String>,
) -> Option<DeepLinkIpcEndpoint> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Duration;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let local_addr = listener.local_addr().ok()?;
    let secret = random_ipc_secret();
    let ep = DeepLinkIpcEndpoint {
        port: local_addr.port(),
        secret: secret.clone(),
        pid: std::process::id(),
    };
    let _ = std::thread::Builder::new()
        .name("srv-deeplink-ipc".into())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = conn.set_write_timeout(Some(Duration::from_millis(500)));
                let mut reader = BufReader::new(conn);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() {
                    let trimmed = line.trim();
                    if let Some((tok, url)) = trimmed.split_once(' ') {
                        if tok == secret && !url.trim().is_empty() {
                            let _ = url_tx.send(url.trim().to_string());
                            let mut stream = reader.into_inner();
                            let _ = stream.write_all(b"OK\n");
                            let _ = stream.flush();
                        }
                    }
                }
            }
        });
    Some(ep)
}

fn spawn_deep_link_ipc_listener(url_tx: tokio::sync::mpsc::UnboundedSender<String>) {
    let Some(ep) = bind_deep_link_ipc_listener(url_tx) else {
        return;
    };
    let ipc_path = deep_link_ipc_path();
    if let Some(parent) = ipc_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(&ep) {
        let tmp = ipc_path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, &ipc_path);
        }
    }
}

/// Ensures the OS `srv://` URL protocol points to the currently running `srv-desktop` binary
/// even when installed via `install.ps1`, portable `.exe`, or after self-update.
fn ensure_url_protocol_registered() {
    #[cfg(target_os = "windows")]
    {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        if updater::is_dev_build_exe(&exe) {
            return;
        }
        let exe_str = exe.to_string_lossy();
        let exe_clean = exe_str.strip_prefix(r"\\?\").unwrap_or(&exe_str);
        let cmd = format!("\"{exe_clean}\" \"%1\"");
        if let Ok(root) = windows_registry::CURRENT_USER.create(r"Software\Classes\srv") {
            let _ = root.set_string("", "URL:SRV Workspace Invite");
            let _ = root.set_string("URL Protocol", "");
            if let Ok(icon) = root.create("DefaultIcon") {
                let _ = icon.set_string("", format!("\"{exe_clean}\",0"));
            }
            if let Ok(open_cmd) = root.create(r"shell\open\command") {
                let _ = open_cmd.set_string("", cmd);
            }
        }
    }
}

fn main() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    configure_linux_allocator();

    updater::maybe_handoff_to_user_update();
    updater::cleanup_stale_update_artifacts();

    let initial_invite_url = std::env::args().skip(1).find(|a| {
        let low = a.to_ascii_lowercase();
        low.starts_with("srv://") || low.starts_with("https://") || low.starts_with("http://")
    });
    if let Some(ref url) = initial_invite_url {
        if try_forward_deep_link_to_running_instance(url) {
            return;
        }
    }

    ensure_url_protocol_registered();

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("srv-net")
            .enable_all()
            .build()
            .expect("failed to start tokio runtime"),
    );

    let (url_tx, mut url_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    spawn_deep_link_ipc_listener(url_tx.clone());
    if let Some(u) = initial_invite_url {
        let _ = url_tx.send(u);
    }

    let app = Application::new().with_assets(icons::EmbeddedAssets);
    let url_tx_open = url_tx.clone();
    app.on_open_urls(move |urls| {
        for u in urls {
            let _ = url_tx_open.send(u);
        }
    });
    app.run(move |cx: &mut App| {
        theme::refresh_os_accessibility();
        theme::init_platform_fonts(&cx.text_system().all_font_names());
        let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
        let rt_clone = rt.clone();
        let main_win = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(window_titlebar_options("SRV")),
                    window_background: theme::preferred_window_background(),
                    app_id: Some("srv-desktop".into()),
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| Workspace::new(rt_clone, window, cx)),
            )
            .expect("failed to open SRV window");
        register_native_menus(main_win, cx);
        window_icon::apply();
        cx.activate(true);
        trim_process_memory();

        let win_url = main_win;
        cx.spawn(async move |cx| {
            while let Some(url) = url_rx.recv().await {
                let _ = cx.update(|cx| {
                    cx.activate(true);
                    let _ = win_url.update(cx, |ws, window, cx| {
                        ws.handle_deep_link_url(url, window, cx);
                    });
                });
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod deep_link_ipc_tests {
    use super::*;

    #[test]
    fn deep_link_ipc_delivers_valid_secret_and_rejects_wrong_secret() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let ep = bind_deep_link_ipc_listener(tx).expect("bind ipc");
        let bad = DeepLinkIpcEndpoint {
            port: ep.port,
            secret: "wrong-secret".into(),
            pid: 0,
        };
        assert!(!forward_deep_link_to_endpoint(&bad, "srv://join?host=a&code=1234"));
        assert!(rx.try_recv().is_err());

        let link = "srv://join?host=srv.example.com&code=ABCD-EF23";
        assert!(forward_deep_link_to_endpoint(&ep, link));
        assert_eq!(rx.try_recv().ok().as_deref(), Some(link));
    }
}
