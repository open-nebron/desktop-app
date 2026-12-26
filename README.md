# Nebron Desktop

Lightweight native desktop app for **Nebron** built with **Rust + Tauri v2 + TypeScript**.

Connects directly to `https://app.nebron.live` (or a self-hosted server URL) with an injected native bridge (`window.__NEBRON_DESKTOP__`) so **100% of Nebron web features and UI** stay in sync automatically — Feed, Reels, Live, Stories, Spaces, Open Community, DMs, Group Chats, E2EE, Voice Channels, Calls, Crystel Lite / Crystel, Zenuxs Wallet, Bots, and Settings.

## Downloads (All Platforms)

| Platform | Version | Downloads |
| :--- | :--- | :--- |
| **Web App** | Always Latest | [Launch Web App (`app.nebron.live`)](https://app.nebron.live) · [Sign In](https://app.nebron.live/login) · [Register](https://app.nebron.live/register) |
| **Android** | `v1.0.0` | [APK (158 MB, Android 8+)](https://drive.zenuxs.in/s/3kiUNwBm7b46NoQ/download) |
| **Windows** | `v1.1.3` | [Setup `.exe` (2.4 MB)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.3/Nebron_1.1.3_x64-setup.exe) · [Installer `.msi` (3.4 MB)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.3/Nebron_1.1.3_x64_en-US.msi) |
| **Linux** | `v1.1.3` | [Debian/Ubuntu `.deb` (4.2 MB)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.3/Nebron_1.1.3_amd64.deb) · [`.AppImage` (79 MB)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.3/Nebron_1.1.3_amd64.AppImage) · [Fedora/RHEL `.rpm` (4.2 MB)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.3/Nebron-1.1.3-1.x86_64.rpm) |
| **macOS** | `v1.1.0` | [Universal `.dmg` (7.0 MB, Apple Silicon + Intel)](https://github.com/open-nebron/desktop-app/releases/download/v1.1.0/Nebron_1.1.0_universal.dmg) |

- **All Desktop Releases:** https://github.com/open-nebron/desktop-app/releases
- **Landing Page Downloads:** https://nebron.live/downloads
- **Zenuxs Hub:** https://account.zenuxs.in/apps

## Desktop Features Built in Rust
- **System tray** with `Open Nebron`, `Toggle Mute`, `Toggle Deafen`, `Quick Switcher (Ctrl+K)`, `Desktop Settings`, `Check for Updates`, and `Quit`.
- **Close-to-tray & active VC protection** — accidentally closing the window keeps your voice call alive in the tray.
- **Global shortcuts** (`Ctrl/Cmd+Shift+M` mute, `Ctrl/Cmd+Shift+D` deafen, configurable).
- **Unread badge counter** synced automatically to the window title and tray tooltip.
- **`nebron://` deep links** (invites, spaces, DMs, reels, posts, Crystel, settings).
- **Single-instance lock & window state persistence** (remembers size, position, and maximized state).
- **Launch on startup** (`tauri-plugin-autostart`).
- **Native OS notifications** and safe **external link routing** (non-Nebron links open in your system browser).
- **Offline splash & server switcher** for self-hosted instances.
- **Auto-updater** (`tauri-plugin-updater`) wired to GitHub Releases.

## Supported Platforms
- **Windows:** Windows 10 / 11 (`.exe` / `.msi`)
- **macOS:** macOS 11+ Universal (Apple Silicon & Intel `.dmg` / `.app`)
- **Linux:** Ubuntu / Debian / Fedora / Arch (`.AppImage` / `.deb` / `.rpm`)

## Local Development

### 1. Install dependencies
```bash
npm install
```

On **Linux (Ubuntu/Debian)**, install Tauri v2 system libraries once:
```bash
sudo apt-get update && sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf \
  libssl-dev libxdo-dev libayatana-appindicator3-dev
```

### 2. Run in dev mode
```bash
npm run tauri:dev
```

### 3. Build production installer
```bash
npm run tauri:build
```

## Automated Cross-Platform Releases
Push a version tag (e.g. `git tag v1.0.0 && git push origin v1.0.0`) or trigger **Release Nebron Desktop** manually from GitHub Actions to build Windows, macOS Universal, and Linux installers automatically.

## License
MIT
