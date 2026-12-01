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

fn main() {
    updater::maybe_handoff_to_user_update();
    updater::cleanup_stale_update_artifacts();
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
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
            #[cfg(target_os = "linux")]
            unsafe {
                libc::malloc_trim(0);
            }
        });
}
