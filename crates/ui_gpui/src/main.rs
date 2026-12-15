#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use clap::Parser;
use gpui::{px, size, AppContext, Bounds, Pixels, WindowOptions};
use std::time::Duration;
use uwu_core_workspace::{AppSettings, WorkspaceStore};
use uwu_icons::UwuIconAssets;
use uwu_ui_core::cli::CliArgs;
use uwu_ui_gpui::GpuiShellRoot;

fn build_main_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    uwu_ui_gpui::build_window_options(bounds)
}

fn main() {
    let cli = CliArgs::parse();

    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("uwulog-gpui: failed to initialize Tokio runtime: {err}");
            std::process::exit(1);
        }
    };
    let _guard = rt.enter();

    // Clean up orphaned disk spill directories older than 7 days off the UI thread.
    rt.spawn_blocking(|| {
        let root = uwu_core_util::app_spill_dir();
        let _ = uwu_core_util::cleanup_stale_spill_dirs(&root, Duration::from_secs(7 * 24 * 3600));
    });

    let store = WorkspaceStore::load();
    let settings = AppSettings::load();
    let _ = uwu_ui_core::theme::ensure_template_file();
    let _ = uwu_core_keymap::ensure_sample_config_file(None);

    gpui_platform::application()
        .with_assets(UwuIconAssets)
        .run(move |cx| {
            uwu_ui_gpui::load_embedded_fonts(cx);
            cx.set_text_rendering_mode(gpui::TextRenderingMode::PlatformDefault);
            cx.on_text_scale_factor_change(|cx| {
                cx.refresh_windows();
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let options = build_main_window_options(bounds);

            cx.spawn(async move |cx| {
                if let Err(err) = cx
                    .open_window(options, move |window, cx| {
                        #[cfg(target_os = "macos")]
                        window.set_native_titlebar_visibility(false);
                        let root_entity = cx.new(|cx| {
                            GpuiShellRoot::new_with_startup_and_settings(
                                cli, store, settings, window, cx,
                            )
                        });

                        // Ensure OS window close (X button / Alt+F4) cleanly stops sources and persists state.
                        let close_weak = root_entity.downgrade();
                        window.on_window_should_close(cx, move |_window, cx| {
                            let _ = close_weak.update(cx, |shell, _cx| {
                                shell.shutdown_and_persist(true);
                            });
                            true
                        });

                        // Ensure platform/app-wide quit (Cmd+Q / cx.quit()) cleanly stops sources and persists state.
                        let quit_weak = root_entity.downgrade();
                        cx.on_app_quit(move |cx| {
                            let _ = quit_weak.update(cx, |shell, _cx| {
                                shell.shutdown_and_persist(true);
                            });
                            async {}
                        })
                        .detach();

                        root_entity
                    })
                    .await
                {
                    eprintln!("uwulog-gpui: failed to open main window: {err}");
                    cx.update(|cx| cx.quit());
                } else {
                    cx.update(|cx| cx.activate(true));
                }
            })
            .detach();
        });

    rt.shutdown_background();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, WindowDecorations};

    #[test]
    fn main_window_options_enforce_csd_without_duplicate_os_chrome() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(800.0)));
        let opts = build_main_window_options(bounds);
        assert_eq!(opts.window_decorations, Some(WindowDecorations::Client));
        assert!(opts.app_owns_titlebar_drag);
        assert_eq!(opts.window_min_size, Some(size(px(800.0), px(500.0))));
        assert_eq!(opts.app_id.as_deref(), Some(uwu_ui_gpui::APP_ID));
        let icon = opts
            .icon
            .as_ref()
            .expect("embedded app icon should decode for taskbar/X11 support");
        assert_eq!(icon.dimensions(), (256, 256));
        let titlebar = opts
            .titlebar
            .expect("titlebar options should preserve OS window title and resizability");
        assert!(titlebar.appears_transparent);
        assert!(titlebar.traffic_light_position.is_none());
        assert_eq!(titlebar.title.as_deref(), Some("Uwu Log"));
    }
}
