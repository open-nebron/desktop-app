import { invoke } from '@tauri-apps/api/core';
import type { DesktopSettings } from './bridge-types';

const DEFAULT_SERVER_URL = 'https://app.nebron.live';

const statusText = document.getElementById('status-text') as HTMLParagraphElement;
const spinner = document.getElementById('spinner') as HTMLDivElement;
const errorPanel = document.getElementById('error-panel') as HTMLDivElement;
const errorDetail = document.getElementById('error-detail') as HTMLParagraphElement;
const settingsPanel = document.getElementById('settings-panel') as HTMLDivElement;
const retryBtn = document.getElementById('retry-btn') as HTMLButtonElement;
const settingsToggle = document.getElementById('settings-toggle') as HTMLButtonElement;
const saveSettingsBtn = document.getElementById('save-settings-btn') as HTMLButtonElement;
const resetUrlBtn = document.getElementById('reset-url-btn') as HTMLButtonElement;
const serverUrlInput = document.getElementById('server-url') as HTMLInputElement;
const closeToTrayInput = document.getElementById('close-to-tray') as HTMLInputElement;
const launchStartupInput = document.getElementById('launch-startup') as HTMLInputElement;
const pttShortcutInput = document.getElementById('ptt-shortcut') as HTMLInputElement;
const versionLabel = document.getElementById('version-label') as HTMLSpanElement;

let retryTimer: number | null = null;

function clearRetryTimer() {
  if (retryTimer !== null) {
    window.clearInterval(retryTimer);
    retryTimer = null;
  }
}

async function loadSettings(): Promise<DesktopSettings> {
  try {
    return await invoke<DesktopSettings>('get_desktop_settings');
  } catch {
    return {
      serverUrl: DEFAULT_SERVER_URL,
      closeToTray: true,
      startMinimized: false,
      launchOnStartup: false,
      pttShortcut: '',
      muteShortcut: 'CommandOrControl+Shift+M',
      deafenShortcut: 'CommandOrControl+Shift+D',
      notificationsEnabled: true,
      badgeOnTray: true,
      zoomFactor: 1.0,
    };
  }
}

function hydrateForm(settings: DesktopSettings) {
  serverUrlInput.value = settings.serverUrl || DEFAULT_SERVER_URL;
  closeToTrayInput.checked = Boolean(settings.closeToTray);
  launchStartupInput.checked = Boolean(settings.launchOnStartup);
  pttShortcutInput.value = settings.pttShortcut || '';
}

function normalizeUrl(raw: string): string {
  const trimmed = raw.trim().replace(/\/+$/, '');
  if (!trimmed) return DEFAULT_SERVER_URL;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      return DEFAULT_SERVER_URL;
    }
    return parsed.origin;
  } catch {
    return DEFAULT_SERVER_URL;
  }
}

async function probeAndLaunch(url: string) {
  clearRetryTimer();
  errorPanel.classList.add('hidden');
  settingsPanel.classList.add('hidden');
  spinner.classList.remove('hidden');
  statusText.textContent = `Connecting to ${url.replace(/^https?:\/\//, '')}…`;

  try {
    const reachable = await invoke<boolean>('probe_server', { url });
    if (!reachable) {
      throw new Error(`Could not reach ${url}. Check your internet connection or server URL.`);
    }
    statusText.textContent = 'Launching Nebron…';
    window.location.replace(url);
  } catch (err) {
    spinner.classList.add('hidden');
    statusText.textContent = 'Unable to connect';
    const baseMsg = err instanceof Error ? err.message : `Could not reach ${url}.`;
    let seconds = 10;
    errorDetail.textContent = `${baseMsg} Retrying in ${seconds}s…`;
    errorPanel.classList.remove('hidden');
    retryTimer = window.setInterval(() => {
      seconds -= 1;
      if (seconds <= 0) {
        clearRetryTimer();
        void probeAndLaunch(url);
      } else {
        errorDetail.textContent = `${baseMsg} Retrying in ${seconds}s…`;
      }
    }, 1000);
  }
}

async function boot() {
  try {
    const info = await invoke<{ version: string }>('get_desktop_info');
    if (info?.version) versionLabel.textContent = `v${info.version}`;
  } catch {
    // Ignore outside Tauri runtime
  }

  const settings = await loadSettings();
  hydrateForm(settings);

  const openSettings = new URLSearchParams(window.location.search).get('settings') === '1';
  if (openSettings) {
    spinner.classList.add('hidden');
    statusText.textContent = 'Desktop Settings';
    settingsPanel.classList.remove('hidden');
    return;
  }

  await probeAndLaunch(normalizeUrl(settings.serverUrl));
}

retryBtn.addEventListener('click', () => {
  void probeAndLaunch(normalizeUrl(serverUrlInput.value));
});

settingsToggle.addEventListener('click', () => {
  clearRetryTimer();
  settingsPanel.classList.toggle('hidden');
});

resetUrlBtn.addEventListener('click', () => {
  serverUrlInput.value = DEFAULT_SERVER_URL;
});

saveSettingsBtn.addEventListener('click', () => {
  void (async () => {
    const nextUrl = normalizeUrl(serverUrlInput.value);
    try {
      await invoke('save_desktop_settings', {
        patch: {
          serverUrl: nextUrl,
          closeToTray: closeToTrayInput.checked,
          launchOnStartup: launchStartupInput.checked,
          pttShortcut: pttShortcutInput.value.trim(),
        },
      });
    } catch {
      // Fallback to navigate anyway
    }
    await probeAndLaunch(nextUrl);
  })();
});

const getWin = () => {
  const t = (window as unknown as { __TAURI__?: { window?: { getCurrentWindow?: () => { minimize: () => Promise<void>; toggleMaximize: () => Promise<void>; close: () => Promise<void>; startDragging: () => Promise<void> } } } }).__TAURI__;
  return t?.window?.getCurrentWindow?.() ?? null;
};

const ltb = document.getElementById('local-titlebar');
if (ltb) {
  ltb.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement | null)?.closest('button')) return;
    const w = getWin();
    if (w) void w.startDragging().catch(() => undefined);
    else void invoke('window_start_drag').catch(() => undefined);
  });
  ltb.addEventListener('dblclick', (e) => {
    if ((e.target as HTMLElement | null)?.closest('button')) return;
    const w = getWin();
    if (w) void w.toggleMaximize().catch(() => undefined);
    else void invoke('window_toggle_maximize').catch(() => undefined);
  });
}
document.getElementById('ltb-min')?.addEventListener('click', (e) => {
  e.stopPropagation();
  const w = getWin();
  if (w) void w.minimize().catch(() => undefined);
  else void invoke('window_minimize').catch(() => undefined);
});
document.getElementById('ltb-max')?.addEventListener('click', (e) => {
  e.stopPropagation();
  const w = getWin();
  if (w) void w.toggleMaximize().catch(() => undefined);
  else void invoke('window_toggle_maximize').catch(() => undefined);
});
document.getElementById('ltb-close')?.addEventListener('click', (e) => {
  e.stopPropagation();
  const w = getWin();
  if (w) void w.close().catch(() => undefined);
  else void invoke('window_close').catch(() => undefined);
});

void boot();
