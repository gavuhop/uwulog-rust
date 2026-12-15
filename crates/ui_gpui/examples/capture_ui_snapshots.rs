//! Captures real WGPU-rendered PNG screenshots of every major Uwu Log GPUI screen
//! for pixel-by-pixel visual inspection and parity comparison against the egui oracle.

use anyhow::{Context as AnyhowContext, Result};
use gpui::{px, size, AppContext, HeadlessAppContext};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{
    SourceType, SshConnection, Workspace, WorkspaceLocation, WorkspaceStore, WslConnection,
};
use uwu_icons::{IconName, UwuIconAssets};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::OverlayLayer;
use uwu_ui_core::state::{ActiveTab, ColumnItem};
use uwu_ui_gpui::views::toasts::{ToastDismiss, ToastTone};
use uwu_ui_gpui::GpuiShellRoot;

fn make_sample_logs() -> Vec<LogEvent> {
    let entries: &[(&str, &str, LogColor, &str, &str, u64)] = &[
        (
            "2026-04-01T10:15:01.102Z",
            "INFO",
            LogColor::Green,
            "auth-api",
            "HTTP server listening on 0.0.0.0:8080 (workers=8)",
            12,
        ),
        (
            "2026-04-01T10:15:01.455Z",
            "DEBUG",
            LogColor::Default,
            "db-pool",
            "Acquired PostgreSQL connection pool slot #3 (idle=7, active=3)",
            4,
        ),
        (
            "2026-04-01T10:15:02.018Z",
            "WARN",
            LogColor::Yellow,
            "rate-limit",
            "Approaching burst threshold for tenant=acme-corp (92/100 req/s)",
            18,
        ),
        (
            "2026-04-01T10:15:02.310Z",
            "ERROR",
            LogColor::Red,
            "auth-api",
            "\x1b[31mDatabase connection timeout\x1b[0m while refreshing session token for user_id=u_94821",
            420,
        ),
        (
            "2026-04-01T10:15:02.889Z",
            "INFO",
            LogColor::Green,
            "billing-worker",
            "Invoice #INV-2026-0491 finalized and queued for webhook delivery",
            67,
        ),
        (
            "2026-04-01T10:15:03.112Z",
            "ERROR",
            LogColor::Red,
            "gateway",
            "\x1b[31m502 Bad Gateway\x1b[0m upstream=http://10.0.4.12:8080/v1/sessions (retry 2/3)",
            1503,
        ),
        (
            "2026-04-01T10:15:03.640Z",
            "INFO",
            LogColor::Green,
            "gateway",
            "Retry succeeded for POST /v1/sessions status=200",
            31,
        ),
        (
            "2026-04-01T10:15:04.005Z",
            "WARN",
            LogColor::Yellow,
            "cache-redis",
            "Evicted 148 stale keys under allkeys-lru policy (mem_used=84.2%)",
            9,
        ),
        (
            "2026-04-01T10:15:04.512Z",
            "INFO",
            LogColor::Green,
            "search-indexer",
            "Flushed 2,048 documents to Apache Arrow hot segment in 3.4ms",
            3,
        ),
        (
            "2026-04-01T10:15:05.001Z",
            "DEBUG",
            LogColor::Default,
            "auth-api",
            "JWT signature verified with key_id=rsa-2026-q2",
            2,
        ),
        (
            "2026-04-01T10:15:05.780Z",
            "INFO",
            LogColor::Green,
            "metrics",
            "Exported Prometheus metrics batch (series=1,240, dropped=0)",
            15,
        ),
        (
            "2026-04-01T10:15:06.210Z",
            "ERROR",
            LogColor::Red,
            "db-pool",
            "Deadlock detected on table `ledger_entries`; transaction rolled back cleanly",
            882,
        ),
    ];

    entries
        .iter()
        .enumerate()
        .map(|(idx, (ts, lvl, color, svc, msg, latency))| {
            let mut fields = LogFields::new();
            fields.insert("timestamp", json!(ts));
            fields.insert("level", json!(lvl));
            fields.insert("message", json!(msg));
            fields.insert("service", json!(svc));
            fields.insert("latency_ms", json!(latency));
            fields.insert("meta.region", json!("ap-southeast-1"));
            fields.insert("meta.az", json!("az-1a"));
            fields.insert("meta.cluster", json!("prod-k8s-01"));
            fields.insert("request_id", json!(format!("req-000{}", idx + 1)));
            if idx == 3 {
                fields.insert("retry_token", serde_json::Value::Null);
            }
            let mut ev = LogEvent::new(*ts, *color, *msg, fields);
            ev.id = (idx + 1) as u64;
            ev
        })
        .collect()
}

fn make_local_ws(name: &str, dir: &str, cmd: &str) -> Workspace {
    let mut ws = Workspace::new(name, WorkspaceLocation::local(dir), SourceType::Process);
    ws.command_str = cmd.to_string();
    ws
}

fn save_shot(
    cx: &mut HeadlessAppContext,
    win: gpui::AnyWindowHandle,
    out_dir: &Path,
    name: &str,
) -> Result<()> {
    cx.run_until_parked();
    let _ = cx.update_window(win, |_, window, cx| {
        window.refresh();
        cx.refresh_windows();
    });
    cx.run_until_parked();
    let img = cx
        .capture_screenshot(win)
        .with_context(|| format!("failed to capture screenshot {name}"))?;
    let path = out_dir.join(name);
    img.save(&path)
        .with_context(|| format!("failed to save {}", path.display()))?;
    println!(
        "Saved {} ({}x{})",
        path.display(),
        img.width(),
        img.height()
    );
    Ok(())
}

fn main() -> Result<()> {
    let out_dir = std::env::var("UWU_SNAPSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/uwu_gpui_snapshots"));
    std::fs::create_dir_all(&out_dir)?;

    let rt = tokio::runtime::Runtime::new()?;
    let _rt_guard = rt.enter();

    let platform = gpui_platform::current_platform(true);
    let text_system = platform.text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(UwuIconAssets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        uwu_ui_gpui::load_embedded_fonts(cx);
    });

    let win = cx.open_window(size(px(1280.0), px(800.0)), |window, cx| {
        cx.new(|cx| {
            let mut root = GpuiShellRoot::new(window, cx);
            // Populate realistic recent workspaces and remote servers for Welcome/Picker/Remote views
            let mut store = WorkspaceStore::default();
            store.add_or_update(make_local_ws(
                "uwulog-rust",
                "/home/dev/projects/uwulog-rust",
                "cargo run --bin server",
            ));
            store.add_or_update(make_local_ws(
                "payments-gateway",
                "/home/dev/projects/payments-gateway",
                "docker compose logs -f",
            ));
            store.add_or_update(make_local_ws(
                "auth-service",
                "/home/dev/projects/auth-service",
                "npm run dev",
            ));
            store
                .ssh_connections
                .push(SshConnection::new("prod-api.internal").with_nickname("Prod API"));
            store
                .wsl_connections
                .push(WslConnection::new("Ubuntu-24.04"));
            *root.workspace_store_mut() = store;
            root
        })
    })?;
    let win_any: gpui::AnyWindowHandle = win.into();

    // 01. Welcome Dark (nord-dimmed) + Toast sample
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx);
                root.toasts_mut().push(
                    IconName::Docker,
                    ToastTone::Neutral,
                    "Dev Container Detected",
                    "Folder has a running Dev Container. Reopen to stream container logs.",
                    None,
                    ToastDismiss::Custom(1),
                );
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "01_welcome_dark.png")?;

    // 02. Welcome Light
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                root.toasts_mut().clear();
                let _ = root.dispatch_action(AppAction::SwitchTheme("light".to_string()), cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "02_welcome_light.png")?;

    // Switch back to nord-dimmed and open a workspace with rich logs
    let sample_logs = make_sample_logs();
    let selected_error = sample_logs[3].clone();
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx);
                let ws = make_local_ws(
                    "uwulog-rust",
                    "/home/dev/projects/uwulog-rust",
                    "cargo run --bin api",
                );
                let _ = root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx);
                if let Some(session) = root.active_session_mut() {
                    session.view.stream_mut(ActiveTab::Filtered).cached_logs = sample_logs.clone();
                    session.view.search.query = "level:error OR service:\"auth-api\"".to_string();
                    session.view.shared.columns.columns.insert(
                        2,
                        ColumnItem {
                            name: "service".to_string(),
                            visible: true,
                            width: 120.0,
                        },
                    );
                    session.view.shared.columns.columns.insert(
                        3,
                        ColumnItem {
                            name: "latency_ms".to_string(),
                            visible: true,
                            width: 90.0,
                        },
                    );
                    session.view.search.history.record("level:error");
                    session
                        .view
                        .search
                        .history
                        .record("service:\"auth-api\" AND latency_ms > 100");
                }
                let _ = root.dispatch_action(AppAction::FocusSearch, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "03_table_header_search.png")?;

    // 04. Table + Detail Inspector (with selected error log)
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.blur_search(cx);
                let _ = root.dispatch_action(
                    AppAction::SelectLog(Some(Box::new(selected_error.clone()))),
                    cx,
                );
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "04_table_with_detail.png")?;

    // 05. Project Picker Popup
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::ToggleProjectPicker, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "05_project_picker.png")?;

    // 06. Main Menu + Theme Submenu
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::CloseProjectPicker, cx);
                let _ = root.dispatch_action(AppAction::ToggleMainMenu, cx);
                root.overlays_mut().push(OverlayLayer::ThemeSubmenu);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "06_main_menu_themes.png")?;

    // 07. Launch Modal
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::CloseMainMenu, cx);
                let _ = root.dispatch_action(AppAction::OpenLaunchModal, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "07_launch_modal.png")?;

    // 08. Columns Modal
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::CloseLaunchModal, cx);
                let _ = root.dispatch_action(AppAction::OpenColumnsModal, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "08_columns_modal.png")?;

    // 09. Keymap Modal
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::CloseColumnsModal, cx);
                let _ = root.dispatch_action(AppAction::OpenKeymapModal, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "09_keymap_modal.png")?;

    // 10. Remote Servers Modal
    let _ = cx.update_window(win_any, |view, _, cx| {
        if let Ok(root) = view.downcast::<GpuiShellRoot>() {
            root.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::CloseKeymapModal, cx);
                let _ = root.dispatch_action(AppAction::OpenRemoteServersModal, cx);
                cx.notify();
            });
        }
    });
    save_shot(&mut cx, win_any, &out_dir, "10_remote_servers_modal.png")?;

    println!(
        "All 10 GPUI screenshots captured cleanly into {}",
        out_dir.display()
    );
    Ok(())
}
