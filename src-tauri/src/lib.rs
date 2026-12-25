mod settings;

use settings::{
    load_settings, normalize_server_url, save_settings, DesktopSettings, DesktopSettingsPatch,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as AutostartExt;
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;

const TRAY_ID: &str = "nebron-tray";

pub struct AppRuntimeState {
    settings: Mutex<DesktopSettings>,
    voice_active: AtomicBool,
    quitting: AtomicBool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DesktopInfo {
    version: String,
    os: String,
    arch: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCheckResult {
    available: bool,
    version: Option<String>,
}

fn dispatch_to_web(app: &AppHandle, action: &str, payload: Option<&str>) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let payload_js = match payload {
        Some(p) => serde_json::to_string(p).unwrap_or_else(|_| "null".to_string()),
        None => "null".to_string(),
    };
    let js = format!(
        "window.__NEBRON_DESKTOP_DISPATCH__ && window.__NEBRON_DESKTOP_DISPATCH__({:?}, {});",
        action, payload_js
    );
    let _ = win.eval(&js);
}

fn focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn map_deep_link_to_path(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "nebron" {
        return None;
    }
    let host = parsed.host_str().unwrap_or("");
    let path = parsed.path().trim_start_matches('/');
    let query = parsed
        .query()
        .map(|q| format!("?{}", q))
        .unwrap_or_default();

    let route = match (host, path) {
        ("join", code) if !code.is_empty() => format!("/spaces/join/{}", code),
        ("invite", code) if !code.is_empty() => format!("/spaces/join/{}", code),
        ("space", rest) if !rest.is_empty() => format!("/spaces/{}", rest),
        ("spaces", rest) if !rest.is_empty() => format!("/spaces/{}", rest),
        ("chat", rest) if !rest.is_empty() => format!("/chat/{}", rest),
        ("reel", id) if !id.is_empty() => format!("/reels/{}", id),
        ("reels", rest) if !rest.is_empty() => format!("/reels/{}", rest),
        ("post", id) if !id.is_empty() => format!("/posts/{}", id),
        ("user", name) if !name.is_empty() => format!("/{}", name),
        ("crystel", _) => "/crystel".to_string(),
        ("settings", rest) if !rest.is_empty() => format!("/settings/{}", rest),
        ("settings", _) => "/settings".to_string(),
        ("", p) if !p.is_empty() => format!("/{}", p),
        _ => "/".to_string(),
    };
    Some(format!("{}{}", route, query))
}

fn register_global_shortcuts(app: &AppHandle, settings: &DesktopSettings) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let mute_key = settings.mute_shortcut.trim().to_string();
    if !mute_key.is_empty() {
        let handle = app.clone();
        let _ = gs.on_shortcut(mute_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                dispatch_to_web(&handle, "toggle_mute", None);
            }
        });
    }

    let deafen_key = settings.deafen_shortcut.trim().to_string();
    if !deafen_key.is_empty() && deafen_key != mute_key {
        let handle = app.clone();
        let _ = gs.on_shortcut(deafen_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                dispatch_to_web(&handle, "toggle_deafen", None);
            }
        });
    }

    // Hold-to-talk global Push-to-Talk shortcut (pressed = unmute, released = mute)
    let ptt_key = settings.ptt_shortcut.trim().to_string();
    if !ptt_key.is_empty() && ptt_key != mute_key && ptt_key != deafen_key {
        let handle = app.clone();
        let _ = gs.on_shortcut(
            ptt_key.as_str(),
            move |_app, _shortcut, event| match event.state {
                ShortcutState::Pressed => dispatch_to_web(&handle, "ptt_down", None),
                ShortcutState::Released => dispatch_to_web(&handle, "ptt_up", None),
            },
        );
    }
}

#[tauri::command]
fn get_desktop_info(app: AppHandle) -> DesktopInfo {
    DesktopInfo {
        version: app.package_info().version.to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
    }
}

#[tauri::command]
fn get_desktop_settings(state: State<'_, AppRuntimeState>) -> DesktopSettings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

#[tauri::command]
fn save_desktop_settings(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    patch: DesktopSettingsPatch,
) -> Result<DesktopSettings, String> {
    let mut current = state
        .settings
        .lock()
        .map_err(|_| "Failed to acquire settings lock".to_string())?;

    if let Some(url) = patch.server_url {
        current.server_url = normalize_server_url(&url);
    }
    if let Some(v) = patch.close_to_tray {
        current.close_to_tray = v;
    }
    if let Some(v) = patch.start_minimized {
        current.start_minimized = v;
    }
    if let Some(v) = patch.launch_on_startup {
        current.launch_on_startup = v;
        let autostart = app.autolaunch();
        if v {
            let _ = autostart.enable();
        } else {
            let _ = autostart.disable();
        }
    }
    if let Some(v) = patch.ptt_shortcut {
        current.ptt_shortcut = v.trim().to_string();
    }
    if let Some(v) = patch.mute_shortcut {
        current.mute_shortcut = v.trim().to_string();
    }
    if let Some(v) = patch.deafen_shortcut {
        current.deafen_shortcut = v.trim().to_string();
    }
    if let Some(v) = patch.notifications_enabled {
        current.notifications_enabled = v;
    }

    let snapshot = current.clone();
    drop(current);

    save_settings(&app, &snapshot)?;
    register_global_shortcuts(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
async fn probe_server(url: String) -> bool {
    let target = normalize_server_url(&url);
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    match client.get(&target).send().await {
        Ok(res) => res.status().as_u16() < 500,
        Err(_) => false,
    }
}

#[tauri::command]
fn set_unread_badge(app: AppHandle, count: u32) {
    let title = if count > 0 {
        format!("({}) Nebron", count)
    } else {
        "Nebron".to_string()
    };
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_title(&title);
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let tooltip = if count > 0 {
            format!("Nebron — {} unread", count)
        } else {
            "Nebron".to_string()
        };
        let _ = tray.set_tooltip(Some(&tooltip));
    }
}

#[tauri::command]
fn set_voice_active(state: State<'_, AppRuntimeState>, active: bool) {
    state.voice_active.store(active, Ordering::Relaxed);
}

#[tauri::command]
fn show_native_notification(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    title: String,
    body: String,
) {
    let enabled = state
        .settings
        .lock()
        .map(|s| s.notifications_enabled)
        .unwrap_or(true);
    if !enabled {
        return;
    }
    let _ = app.notification().builder().title(title).body(body).show();
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Only http/https URLs are permitted".to_string());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_desktop_settings(app: AppHandle) {
    focus_main_window(&app);
    dispatch_to_web(&app, "navigate", Some("/settings/desktop"));
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<bool, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    update
        .download_and_install(|_chunk, _total| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
}

#[tauri::command]
async fn check_for_updates(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    match updater.check().await.map_err(|e| e.to_string())? {
        Some(update) => Ok(UpdateCheckResult {
            available: true,
            version: Some(update.version),
        }),
        None => Ok(UpdateCheckResult {
            available: false,
            version: None,
        }),
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_item = MenuItem::with_id(app, "open", "Open Nebron", true, None::<&str>)?;
    let mute_item = MenuItem::with_id(app, "toggle_mute", "Toggle Mute", true, None::<&str>)?;
    let deafen_item = MenuItem::with_id(app, "toggle_deafen", "Toggle Deafen", true, None::<&str>)?;
    let switcher_item = MenuItem::with_id(
        app,
        "quick_switcher",
        "Quick Switcher (Ctrl+K)",
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let settings_item = MenuItem::with_id(app, "settings", "Desktop Settings", true, None::<&str>)?;
    let update_item = MenuItem::with_id(
        app,
        "check_updates",
        "Check for Updates",
        true,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Nebron", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &mute_item,
            &deafen_item,
            &switcher_item,
            &sep1,
            &settings_item,
            &update_item,
            &sep2,
            &quit_item,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Nebron")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => focus_main_window(app),
            "toggle_mute" => dispatch_to_web(app, "toggle_mute", None),
            "toggle_deafen" => dispatch_to_web(app, "toggle_deafen", None),
            "quick_switcher" => {
                focus_main_window(app);
                dispatch_to_web(app, "open_quick_switcher", None);
            }
            "settings" => {
                focus_main_window(app);
                dispatch_to_web(app, "navigate", Some("/settings/desktop"));
            }
            "check_updates" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(updater) = handle.updater() {
                        if let Ok(Some(update)) = updater.check().await {
                            let _ = handle
                                .notification()
                                .builder()
                                .title("Nebron update available")
                                .body(format!("Version {} is ready to install.", update.version))
                                .show();
                        } else {
                            let _ = handle
                                .notification()
                                .builder()
                                .title("Nebron is up to date")
                                .body(format!("Running v{}.", handle.package_info().version))
                                .show();
                        }
                    }
                });
            }
            "quit" => {
                if let Some(state) = app.try_state::<AppRuntimeState>() {
                    state.quitting.store(true, Ordering::Relaxed);
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                focus_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            focus_main_window(app);
            for arg in args {
                if let Some(path) = map_deep_link_to_path(&arg) {
                    dispatch_to_web(app, "navigate", Some(&path));
                }
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let loaded = load_settings(app.handle());
            register_global_shortcuts(app.handle(), &loaded);

            app.manage(AppRuntimeState {
                settings: Mutex::new(loaded.clone()),
                voice_active: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
            });

            // Inject native bridge into every loaded web page (incl. app.nebron.live)
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.eval(include_str!("bridge.js"));
                if loaded.start_minimized || std::env::args().any(|a| a == "--minimized") {
                    let _ = win.hide();
                }
            }

            let _ = setup_tray(app.handle());

            // Listen for nebron:// deep link events at runtime
            let dl_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                focus_main_window(&dl_handle);
                for url in event.urls() {
                    if let Some(path) = map_deep_link_to_path(url.as_str()) {
                        dispatch_to_web(&dl_handle, "navigate", Some(&path));
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if let Some(state) = app.try_state::<AppRuntimeState>() {
                    if state.quitting.load(Ordering::Relaxed) {
                        return;
                    }
                    let close_to_tray = state
                        .settings
                        .lock()
                        .map(|s| s.close_to_tray)
                        .unwrap_or(true);
                    let in_voice = state.voice_active.load(Ordering::Relaxed);
                    // Minimize to tray instead of killing app when closeToTray is enabled OR in active VC
                    if close_to_tray || in_voice {
                        api.prevent_close();
                        let _ = window.hide();
                        if in_voice {
                            let _ = app
                                .notification()
                                .builder()
                                .title("Still connected to voice")
                                .body("Nebron moved to the tray so your call stays active.")
                                .show();
                        }
                    }
                }
            }
        })
        .on_page_load(|webview, _payload| {
            let _ = webview.eval(include_str!("bridge.js"));
        })
        .invoke_handler(tauri::generate_handler![
            get_desktop_info,
            get_desktop_settings,
            save_desktop_settings,
            probe_server,
            set_unread_badge,
            set_voice_active,
            show_native_notification,
            open_external_url,
            open_desktop_settings,
            check_for_updates,
            install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nebron desktop application");
}
