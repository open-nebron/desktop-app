use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

pub const DEFAULT_SERVER_URL: &str = "https://app.nebron.live";

fn default_true() -> bool {
    true
}

fn default_zoom() -> f64 {
    1.0
}

pub fn clamp_zoom(factor: f64) -> f64 {
    if !factor.is_finite() {
        return 1.0;
    }
    (factor.clamp(0.7, 1.5) * 20.0).round() / 20.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettings {
    pub server_url: String,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub launch_on_startup: bool,
    pub ptt_shortcut: String,
    pub mute_shortcut: String,
    pub deafen_shortcut: String,
    pub notifications_enabled: bool,
    #[serde(default = "default_true")]
    pub badge_on_tray: bool,
    #[serde(default = "default_zoom")]
    pub zoom_factor: f64,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_string(),
            close_to_tray: true,
            start_minimized: false,
            launch_on_startup: false,
            ptt_shortcut: String::new(),
            mute_shortcut: "CommandOrControl+Shift+M".to_string(),
            deafen_shortcut: "CommandOrControl+Shift+D".to_string(),
            notifications_enabled: true,
            badge_on_tray: true,
            zoom_factor: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettingsPatch {
    pub server_url: Option<String>,
    pub close_to_tray: Option<bool>,
    pub start_minimized: Option<bool>,
    pub launch_on_startup: Option<bool>,
    pub ptt_shortcut: Option<String>,
    pub mute_shortcut: Option<String>,
    pub deafen_shortcut: Option<String>,
    pub notifications_enabled: Option<bool>,
    pub badge_on_tray: Option<bool>,
    pub zoom_factor: Option<f64>,
}

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    let _ = fs::create_dir_all(&dir);
    Some(dir.join("settings.json"))
}

pub fn load_settings(app: &AppHandle) -> DesktopSettings {
    let Some(path) = settings_path(app) else {
        return DesktopSettings::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return DesktopSettings::default();
    };
    serde_json::from_str::<DesktopSettings>(&raw).unwrap_or_default()
}

pub fn save_settings(app: &AppHandle, settings: &DesktopSettings) -> Result<(), String> {
    let path =
        settings_path(app).ok_or_else(|| "Could not resolve config directory".to_string())?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

pub fn normalize_server_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_SERVER_URL.to_string();
    }
    match url::Url::parse(trimmed) {
        Ok(parsed) if parsed.scheme() == "https" || parsed.scheme() == "http" => {
            parsed.origin().ascii_serialization()
        }
        _ => DEFAULT_SERVER_URL.to_string(),
    }
}
