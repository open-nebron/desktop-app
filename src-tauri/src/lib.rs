mod games;
mod settings;

use settings::{
    clamp_zoom, load_settings, normalize_server_url, save_settings, DesktopSettings,
    DesktopSettingsPatch,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as AutostartExt;
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_window_state::StateFlags;

const TRAY_ID: &str = "nebron-tray";

pub struct AppRuntimeState {
    settings: Mutex<DesktopSettings>,
    voice_active: AtomicBool,
    unread_count: AtomicU32,
    quitting: AtomicBool,
}

fn build_tray_icon(with_badge: bool) -> tauri::Result<tauri::image::Image<'static>> {
    let base = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;
    let w = base.width();
    let h = base.height();
    let mut rgba = base.rgba().to_vec();

    if with_badge && w >= 12 && h >= 12 {
        let radius = ((w.min(h) as f32) * 0.22).max(4.0);
        let border = (radius * 0.28).max(1.2);
        let cx = (w as f32) - radius - 1.0;
        let cy = radius + 1.0;

        for y in 0..h {
            for x in 0..w {
                let dx = (x as f32) + 0.5 - cx;
                let dy = (y as f32) + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * w + x) * 4) as usize;
                if dist <= radius {
                    // Crisp coral-red notification badge dot
                    rgba[idx] = 239;
                    rgba[idx + 1] = 68;
                    rgba[idx + 2] = 68;
                    rgba[idx + 3] = 255;
                } else if dist <= radius + border {
                    // Dark ring separator so the badge pops on light & dark bars
                    rgba[idx] = 15;
                    rgba[idx + 1] = 15;
                    rgba[idx + 2] = 18;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    Ok(tauri::image::Image::new_owned(rgba, w, h))
}

fn refresh_tray_presentation(app: &AppHandle) {
    let Some(state) = app.try_state::<AppRuntimeState>() else {
        return;
    };
    let count = state.unread_count.load(Ordering::Relaxed);
    let in_voice = state.voice_active.load(Ordering::Relaxed);
    let badge_enabled = state
        .settings
        .lock()
        .map(|s| s.badge_on_tray)
        .unwrap_or(true);

    let title = if count > 0 {
        format!("({}) Nebron", count)
    } else {
        "Nebron".to_string()
    };
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_title(&title);
    }

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let tooltip = match (count > 0, in_voice) {
            (true, true) => format!("Nebron — {} unread • In Voice", count),
            (true, false) => format!("Nebron — {} unread", count),
            (false, true) => "Nebron — In Voice".to_string(),
            (false, false) => "Nebron".to_string(),
        };
        let _ = tray.set_tooltip(Some(&tooltip));
        if let Ok(icon) = build_tray_icon(count > 0 && badge_enabled) {
            let _ = tray.set_icon(Some(icon));
        }
    }
}

fn normalized_os() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

#[cfg(target_os = "linux")]
fn is_trusted_nebron_uri(uri: Option<&str>) -> bool {
    let Some(raw) = uri else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "nebron.live" || host.ends_with(".nebron.live")
}

#[cfg(target_os = "linux")]
fn configure_linux_webview(win: &tauri::WebviewWindow) {
    let _ = win.with_webview(|platform_webview| {
        use webkit2gtk::glib::object::ObjectExt;
        use webkit2gtk::{
            PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, WebViewExt,
        };

        let wv = platform_webview.inner();
        if let Some(settings) = WebViewExt::settings(&wv) {
            settings.set_enable_webrtc(true);
            settings.set_enable_media_stream(true);
            settings.set_enable_media(true);
            settings.set_enable_media_capabilities(true);
            settings.set_enable_mediasource(true);
            settings.set_enable_webaudio(true);
            settings.set_enable_encrypted_media(true);
        }

        wv.connect_permission_request(|view, req| {
            let uri = WebViewExt::uri(view);
            if req.is::<UserMediaPermissionRequest>() && is_trusted_nebron_uri(uri.as_deref()) {
                req.allow();
                return true;
            }
            false
        });
    });
}

fn inject_bridge(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let version = app.package_info().version.to_string();
    let os = normalized_os();
    let arch = std::env::consts::ARCH;
    let css_json =
        serde_json::to_string(include_str!("desktop.css")).unwrap_or_else(|_| "\"\"".to_string());
    let preamble = format!(
        "window.__NEBRON_DESKTOP_VERSION__ = {:?};\nwindow.__NEBRON_DESKTOP_OS__ = {:?};\nwindow.__NEBRON_DESKTOP_ARCH__ = {:?};\nwindow.__NEBRON_DESKTOP_CSS__ = {};\n",
        version, os, arch, css_json
    );
    let _ = win.eval(&format!("{}{}", preamble, include_str!("bridge.js")));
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
        ("oauth", rest) if !rest.is_empty() => format!("/oauth/{}", rest),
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
    if let Some(v) = patch.badge_on_tray {
        current.badge_on_tray = v;
    }
    let zoom_changed = patch.zoom_factor.map(|z| {
        let clamped = clamp_zoom(z);
        current.zoom_factor = clamped;
        clamped
    });

    let snapshot = current.clone();
    drop(current);

    save_settings(&app, &snapshot)?;
    register_global_shortcuts(&app, &snapshot);
    refresh_tray_presentation(&app);
    if let Some(z) = zoom_changed {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.set_zoom(z);
        }
    }
    Ok(snapshot)
}

#[tauri::command]
fn set_zoom(app: AppHandle, state: State<'_, AppRuntimeState>, factor: f64) -> Result<f64, String> {
    let clamped = clamp_zoom(factor);
    let snapshot = {
        let mut current = state
            .settings
            .lock()
            .map_err(|_| "Failed to acquire settings lock".to_string())?;
        current.zoom_factor = clamped;
        current.clone()
    };
    save_settings(&app, &snapshot)?;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_zoom(clamped);
    }
    Ok(clamped)
}

#[tauri::command]
fn reload_app(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.eval("window.location.reload();");
    }
}

#[tauri::command]
fn focus_window(app: AppHandle) {
    focus_main_window(&app);
}

#[tauri::command]
fn window_minimize(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
}

#[tauri::command]
fn window_toggle_maximize(app: AppHandle) -> bool {
    if let Some(win) = app.get_webview_window("main") {
        let is_max = win.is_maximized().unwrap_or(false);
        if is_max {
            let _ = win.unmaximize();
            return false;
        }
        let _ = win.maximize();
        return true;
    }
    false
}

#[tauri::command]
fn window_is_maximized(app: AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|win| win.is_maximized().ok())
        .unwrap_or(false)
}

#[tauri::command]
fn window_start_drag(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.start_dragging();
    }
}

#[tauri::command]
fn window_close(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.close();
    }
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
fn set_unread_badge(app: AppHandle, state: State<'_, AppRuntimeState>, count: u32) {
    let prev = state.unread_count.swap(count, Ordering::Relaxed);
    if prev != count {
        refresh_tray_presentation(&app);
    }
}

#[tauri::command]
fn set_voice_active(app: AppHandle, state: State<'_, AppRuntimeState>, active: bool) {
    let prev = state.voice_active.swap(active, Ordering::Relaxed);
    if prev != active {
        refresh_tray_presentation(&app);
    }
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
    match app.opener().open_url(&url, None::<&str>) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            eprintln!("[nebron-desktop] opener failed for {}: {}", url, first_err);
            #[cfg(target_os = "linux")]
            {
                for cmd in ["xdg-open", "x-www-browser", "gio"] {
                    let mut c = std::process::Command::new(cmd);
                    if cmd == "gio" {
                        c.arg("open");
                    }
                    c.arg(&url);
                    if c.spawn().is_ok() {
                        return Ok(());
                    }
                }
            }
            Err(first_err.to_string())
        }
    }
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
async fn fetch_platform_update(app: AppHandle) -> Result<serde_json::Value, String> {
    let version = app.package_info().version.to_string();
    let os = normalized_os();
    let url = format!(
        "https://admin-api.nebron.live/public/app-update?platform={}&version={}",
        os,
        url::form_urlencoded::byte_serialize(version.as_bytes()).collect::<String>()
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status()));
    }
    let body = res.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str::<serde_json::Value>(&body).map_err(|e| e.to_string())
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    if let Some(state) = app.try_state::<AppRuntimeState>() {
        state.quitting.store(true, Ordering::Relaxed);
    }
    app.exit(0);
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
    let leave_vc_item =
        MenuItem::with_id(app, "leave_voice", "Leave Voice / Call", true, None::<&str>)?;
    let switcher_item = MenuItem::with_id(
        app,
        "quick_switcher",
        "Quick Switcher (Ctrl+K)",
        true,
        None::<&str>,
    )?;
    let reload_item = MenuItem::with_id(app, "reload", "Reload Nebron", true, None::<&str>)?;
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
            &leave_vc_item,
            &switcher_item,
            &reload_item,
            &sep1,
            &settings_item,
            &update_item,
            &sep2,
            &quit_item,
        ],
    )?;

    let icon = build_tray_icon(false)?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Nebron")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => focus_main_window(app),
            "toggle_mute" => dispatch_to_web(app, "toggle_mute", None),
            "toggle_deafen" => dispatch_to_web(app, "toggle_deafen", None),
            "leave_voice" => dispatch_to_web(app, "leave_voice", None),
            "reload" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.eval("window.location.reload();");
                }
            }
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
                    focus_main_window(&handle);
                    match fetch_platform_update(handle.clone()).await {
                        Ok(data) => {
                            let status = data
                                .get("status")
                                .and_then(|v| v.as_str())
                                .unwrap_or("up_to_date");
                            let latest = data
                                .get("latestVersion")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            if status == "force" || status == "optional" {
                                let json = serde_json::to_string(&data).unwrap_or_default();
                                dispatch_to_web(&handle, "show_update_modal", Some(&json));
                                let _ = handle
                                    .notification()
                                    .builder()
                                    .title(if status == "force" {
                                        "Required Nebron update"
                                    } else {
                                        "Nebron update available"
                                    })
                                    .body(format!("Version {} is ready for {}.", latest, normalized_os()))
                                    .show();
                            } else {
                                let _ = handle
                                    .notification()
                                    .builder()
                                    .title("Nebron is up to date")
                                    .body(format!(
                                        "Running v{} on {}.",
                                        handle.package_info().version,
                                        normalized_os()
                                    ))
                                    .show();
                            }
                        }
                        Err(_) => {
                            if let Ok(updater) = handle.updater() {
                                if let Ok(Some(update)) = updater.check().await {
                                    let _ = handle
                                        .notification()
                                        .builder()
                                        .title("Nebron update available")
                                        .body(format!("Version {} is ready to install.", update.version))
                                        .show();
                                    return;
                                }
                            }
                            let _ = handle
                                .notification()
                                .builder()
                                .title("Update check failed")
                                .body("Could not reach Nebron update server. Try again shortly.")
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
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    StateFlags::all() - StateFlags::DECORATIONS - StateFlags::FULLSCREEN,
                )
                .build(),
        )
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
                unread_count: AtomicU32::new(0),
                quitting: AtomicBool::new(false),
            });

            // Enforce frameless single custom titlebar (prevents double titlebars after upgrading)
            // and apply saved zoom + inject native bridge
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(target_os = "linux")]
                configure_linux_webview(&win);
                let _ = win.set_decorations(false);
                let _ = win.set_fullscreen(false);
                let zoom = clamp_zoom(loaded.zoom_factor);
                if (zoom - 1.0).abs() > f64::EPSILON {
                    let _ = win.set_zoom(zoom);
                }
                inject_bridge(app.handle());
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
        .on_page_load(|webview, payload| {
            let app = webview.app_handle();
            if payload.event() == PageLoadEvent::Started {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.eval("window.__NEBRON_DESKTOP_BOOT__ = true;");
                }
                return;
            }
            if payload.event() == PageLoadEvent::Finished {
                inject_bridge(app);
                if let Some(state) = app.try_state::<AppRuntimeState>() {
                    if let Ok(settings) = state.settings.lock() {
                        let zoom = clamp_zoom(settings.zoom_factor);
                        if (zoom - 1.0).abs() > f64::EPSILON {
                            if let Some(win) = app.get_webview_window("main") {
                                let _ = win.set_zoom(zoom);
                            }
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            games::active_game,
            get_desktop_info,
            get_desktop_settings,
            save_desktop_settings,
            set_zoom,
            reload_app,
            focus_window,
            window_minimize,
            window_toggle_maximize,
            window_is_maximized,
            window_start_drag,
            window_close,
            probe_server,
            set_unread_badge,
            set_voice_active,
            show_native_notification,
            open_external_url,
            open_desktop_settings,
            check_for_updates,
            fetch_platform_update,
            install_update,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nebron desktop application");
}
