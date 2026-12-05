#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod client;
mod config;
mod icons;
mod notifications;
mod settings;
mod terminal;
mod theme;
mod transfer;
mod updater;
mod views;
mod window_icon;

use gpui::{
    px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions,
};
use std::sync::Arc;
use views::workspace::Workspace;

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
}

fn main() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    configure_linux_allocator();

    updater::maybe_handoff_to_user_update();
    updater::cleanup_stale_update_artifacts();
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("srv-net")
            .enable_all()
            .build()
            .expect("failed to start tokio runtime"),
    );

    Application::new()
        .with_assets(icons::EmbeddedAssets)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
            let rt_clone = rt.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("SRV".into()),
                        appears_transparent: false,
                        traffic_light_position: None,
                    }),
                    app_id: Some("srv-desktop".into()),
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| Workspace::new(rt_clone, window, cx)),
            )
            .expect("failed to open SRV window");
            window_icon::apply();
            cx.activate(true);
            trim_process_memory();
        });
}
