use std::collections::HashMap;
use std::process::Command;

fn match_game(output: &str) -> Option<String> {
    let games: HashMap<String, String> = serde_json::from_str(include_str!("games.json")).ok()?;
    output.lines().find_map(|line| {
        let raw = line.trim();
        let executable = raw
            .strip_prefix('"')
            .and_then(|v| v.split('"').next())
            .unwrap_or(raw);
        let file = executable.rsplit(['/', '\\']).next()?.to_lowercase();
        games
            .get(file.strip_suffix(".exe").unwrap_or(&file))
            .cloned()
    })
}

fn detected() -> Option<String> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        Command::new("tasklist.exe")
            .args(["/FO", "CSV", "/NH"])
            .creation_flags(0x08000000)
            .output()
            .ok()?
    };
    #[cfg(not(windows))]
    let output = Command::new("/bin/ps")
        .args(["-x", "-o", "comm="])
        .output()
        .ok()?;
    match_game(&String::from_utf8_lossy(&output.stdout))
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
