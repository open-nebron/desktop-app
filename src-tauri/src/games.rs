use std::collections::HashMap;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};

fn match_game_name(games: &HashMap<String, String>, raw: &str) -> Option<String> {
    let executable = raw
        .trim()
        .strip_prefix('"')
        .and_then(|v| v.split('"').next())
        .unwrap_or(raw.trim());
    let file = executable.rsplit(['/', '\\']).next()?.to_lowercase();
    games
        .get(file.strip_suffix(".exe").unwrap_or(&file))
        .cloned()
}

#[cfg(test)]
fn match_game(output: &str) -> Option<String> {
    let games: HashMap<String, String> = serde_json::from_str(include_str!("games.json")).ok()?;
    output.lines().find_map(|line| match_game_name(&games, line))
}

fn detected() -> Option<String> {
    let games: HashMap<String, String> = serde_json::from_str(include_str!("games.json")).ok()?;
    let mut system = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing()),
    );
    system.refresh_processes(ProcessesToUpdate::All, true);
    system.processes().values().find_map(|process| {
        let name = process.name().to_string_lossy();
        match_game_name(&games, &name)
    })
}

#[tauri::command]
pub async fn active_game(window: tauri::WebviewWindow) -> Option<String> {
    let url = window.url().ok()?;
    if url.origin().ascii_serialization() != "https://app.nebron.live" {
        return None;
    }
    tauri::async_runtime::spawn_blocking(detected)
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_returns_recognized_titles() {
        assert_eq!(
            super::match_game("python\n/bin/cs2\n").as_deref(),
            Some("Counter-Strike 2")
        );
        assert_eq!(
            super::match_game("\"Dota2.exe\",\"123\"").as_deref(),
            Some("Dota 2")
        );
        assert_eq!(super::match_game("browser\nmy-cs2.exe\njava"), None);
    }
}
