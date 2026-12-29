const {
  app,
  BrowserWindow,
  Menu,
  Notification,
  Tray,
  desktopCapturer,
  globalShortcut,
  ipcMain,
  nativeImage,
  session,
  shell,
} = require('electron');
const fs = require('fs');
const path = require('path');

const DEFAULT_SERVER_URL = 'https://app.nebron.live';
const UPDATE_API_BASE = 'https://admin-api.nebron.live/public/app-update';
const CONFIG_DIR = path.join(app.getPath('userData'));
const SETTINGS_FILE = path.join(CONFIG_DIR, 'settings.json');
const WIN_STATE_FILE = path.join(CONFIG_DIR, 'window-state.json');

const DEFAULT_SETTINGS = {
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

let mainWindow = null;
let tray = null;
let settings = { ...DEFAULT_SETTINGS };
let unreadCount = 0;
let voiceActive = false;
let isQuitting = false;

function resourcePath(name) {
  if (app.isPackaged) {
    return path.join(process.resourcesPath, name);
  }
  const map = {
    'games.json': path.join(__dirname, '..', 'src-tauri', 'src', 'games.json'),
    'bridge.js': path.join(__dirname, '..', 'src-tauri', 'src', 'bridge.js'),
    'desktop.css': path.join(__dirname, '..', 'src-tauri', 'src', 'desktop.css'),
    'icon.png': path.join(__dirname, '..', 'src-tauri', 'icons', 'icon.png'),
    'tray-icon.png': path.join(__dirname, '..', 'src-tauri', 'icons', 'tray-icon.png'),
  };
  return map[name] || path.join(__dirname, name);
}

function readJson(filePath, fallback) {
  try {
    return { ...fallback, ...JSON.parse(fs.readFileSync(filePath, 'utf8')) };
  } catch {
    return { ...fallback };
  }
}

function writeJson(filePath, data) {
  try {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, JSON.stringify(data, null, 2), 'utf8');
  } catch {
    // Non-fatal
  }
}

function clampZoom(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 1.0;
  return Math.min(1.5, Math.max(0.7, Math.round(n * 20) / 20));
}

function normalizeServerUrl(raw) {
  const s = String(raw || '').trim();
  if (!s) return DEFAULT_SERVER_URL;
  try {
    const parsed = new URL(/^https?:\/\//i.test(s) ? s : `https://${s}`);
    return parsed.origin;
  } catch {
    return DEFAULT_SERVER_URL;
  }
}

function isInternalHost(hostname) {
  const h = String(hostname || '').toLowerCase();
  return (
    h === 'nebron.live' ||
    h.endsWith('.nebron.live') ||
    h === 'auth.zenuxs.in' ||
    h === 'api.auth.zenuxs.in' ||
    h === 'account.zenuxs.in'
  );
}

function isOAuthUrl(rawUrl) {
  try {
    const u = new URL(rawUrl);
    const h = u.hostname.toLowerCase();
    const p = u.pathname.toLowerCase();
    if (h === 'api.auth.zenuxs.in' && (p.includes('/social/') || p.includes('/oauth/'))) return true;
    if (h === 'accounts.google.com') return true;
    if (h === 'github.com' && p.startsWith('/login/oauth')) return true;
    if (h === 'discord.com' && p.startsWith('/oauth2')) return true;
    return false;
  } catch {
    return false;
  }
}

function stripSocialPopupParam(rawUrl) {
  try {
    const outer = new URL(rawUrl);
    const nested = outer.searchParams.get('redirect');
    if (nested && nested.includes('social_popup=')) {
      const inner = new URL(nested, outer.origin);
      inner.searchParams.delete('social_popup');
      outer.searchParams.set('redirect', inner.pathname + inner.search + inner.hash);
      return outer.toString();
    }
    return outer.toString();
  } catch {
    return rawUrl;
  }
}

function mapDeepLinkToPath(raw) {
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== 'nebron:') return null;
    const host = parsed.hostname || '';
    const p = parsed.pathname.replace(/^\/+/, '');
    const q = parsed.search || '';
    let route = '/';
    if ((host === 'join' || host === 'invite') && p) route = `/spaces/join/${p}`;
    else if ((host === 'space' || host === 'spaces') && p) route = `/spaces/${p}`;
    else if (host === 'chat' && p) route = `/chat/${p}`;
    else if (host === 'reel' && p) route = `/reels/${p}`;
    else if (host === 'reels' && p) route = `/reels/${p}`;
    else if (host === 'post' && p) route = `/posts/${p}`;
    else if (host === 'user' && p) route = `/${p}`;
    else if (host === 'crystel') route = '/crystel';
    else if (host === 'oauth' && p) route = `/oauth/${p}`;
    else if (host === 'settings') route = p ? `/settings/${p}` : '/settings';
    else if (!host && p) route = `/${p}`;
    return `${route}${q}`;
  } catch {
    return null;
  }
}

function dispatchToWeb(action, payload = null) {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const js = `window.__NEBRON_DESKTOP_DISPATCH__ && window.__NEBRON_DESKTOP_DISPATCH__(${JSON.stringify(
    action
  )}, ${JSON.stringify(payload)});`;
  mainWindow.webContents.executeJavaScript(js).catch(() => undefined);
}

function focusMainWindow() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

function refreshTray() {
  const title = unreadCount > 0 ? `(${unreadCount}) Nebron` : 'Nebron';
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.setTitle(title);
  }
  if (!tray) return;
  const tooltip =
    unreadCount > 0 && voiceActive
      ? `Nebron — ${unreadCount} unread • In Voice`
      : unreadCount > 0
      ? `Nebron — ${unreadCount} unread`
      : voiceActive
      ? 'Nebron — In Voice'
      : 'Nebron';
  tray.setToolTip(tooltip);
}

function registerShortcuts() {
  globalShortcut.unregisterAll();
  const muteKey = String(settings.muteShortcut || '').trim();
  if (muteKey) {
    try {
      globalShortcut.register(muteKey, () => dispatchToWeb('toggle_mute'));
    } catch {
      // Invalid shortcut string
    }
  }
  const deafenKey = String(settings.deafenShortcut || '').trim();
  if (deafenKey && deafenKey !== muteKey) {
    try {
      globalShortcut.register(deafenKey, () => dispatchToWeb('toggle_deafen'));
    } catch {
      // Invalid shortcut string
    }
  }
}

async function fetchPlatformUpdate() {
  const version = app.getVersion();
  const url = `${UPDATE_API_BASE}?platform=linux&version=${encodeURIComponent(version)}`;
  const res = await fetch(url, { headers: { Accept: 'application/json' } });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

function showNativeNotification(title, body) {
  if (!settings.notificationsEnabled) return;
  if (!Notification.isSupported()) return;
  new Notification({
    title: String(title || 'Nebron'),
    body: String(body || ''),
    icon: resourcePath('icon.png'),
  }).show();
}

function injectBridge() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  let bridgeJs = '';
  let desktopCss = '';
  try {
    bridgeJs = fs.readFileSync(resourcePath('bridge.js'), 'utf8');
    desktopCss = fs.readFileSync(resourcePath('desktop.css'), 'utf8');
  } catch {
    return;
  }
  const version = app.getVersion();
  const cssTweaks =
    desktopCss +
    '\n/* Electron Linux drag support on frameless titlebar */\n' +
    '#nebron-titlebar { -webkit-app-region: drag; }\n' +
    '#nebron-titlebar button { -webkit-app-region: no-drag; }\n';
  const preamble =
    `window.__NEBRON_DESKTOP_VERSION__ = ${JSON.stringify(version)};\n` +
    `window.__NEBRON_DESKTOP_OS__ = "linux";\n` +
    `window.__NEBRON_DESKTOP_ARCH__ = ${JSON.stringify(process.arch)};\n` +
    `window.__NEBRON_DESKTOP_CSS__ = ${JSON.stringify(cssTweaks)};\n`;
  mainWindow.webContents.executeJavaScript(preamble + bridgeJs).catch(() => undefined);
}

function setupPermissionsAndMedia() {
  const ses = session.defaultSession;

  const isTrustedOrigin = (originUrl) => {
    try {
      const h = new URL(originUrl).hostname;
      return isInternalHost(h);
    } catch {
      return false;
    }
  };

  ses.setPermissionRequestHandler((_wc, permission, callback, details) => {
    const allowed = new Set([
      'media',
      'mediaKeySystem',
      'display-capture',
      'notifications',
      'clipboard-read',
      'clipboard-sanitized-write',
      'fullscreen',
    ]);
    const origin = details?.requestingUrl || _wc?.getURL() || '';
    callback(allowed.has(permission) && isTrustedOrigin(origin));
  });

  ses.setPermissionCheckHandler((wc, permission, requestingOrigin) => {
    const allowed = new Set([
      'media',
      'mediaKeySystem',
      'display-capture',
      'notifications',
      'clipboard-read',
      'clipboard-sanitized-write',
    ]);
    const origin = requestingOrigin || wc?.getURL() || '';
    return allowed.has(permission) && isTrustedOrigin(origin);
  });

  // Native Screen Share support for LiveKit voice channels & calls on Linux!
  if (typeof ses.setDisplayMediaRequestHandler === 'function') {
    ses.setDisplayMediaRequestHandler(async (_request, callback) => {
      try {
        const sources = await desktopCapturer.getSources({
          types: ['screen', 'window'],
          thumbnailSize: { width: 1, height: 1 },
        });
        const primary = sources.find((s) => s.id.startsWith('screen:')) || sources[0];
        if (!primary) {
          callback({});
          return;
        }
        callback({ video: primary, audio: 'loopback' });
      } catch {
        callback({});
      }
    });
  }
}

function setupTray() {
  let icon = nativeImage.createFromPath(resourcePath('tray-icon.png'));
  if (!icon.isEmpty()) {
    icon = icon.resize({ width: 22, height: 22 });
  }
  tray = new Tray(icon);
  tray.setToolTip('Nebron');
  const menu = Menu.buildFromTemplate([
    { label: 'Open Nebron', click: () => focusMainWindow() },
    { label: 'Toggle Mute', click: () => dispatchToWeb('toggle_mute') },
    { label: 'Toggle Deafen', click: () => dispatchToWeb('toggle_deafen') },
    { label: 'Leave Voice / Call', click: () => dispatchToWeb('leave_voice') },
    {
      label: 'Quick Switcher (Ctrl+K)',
      click: () => {
        focusMainWindow();
        dispatchToWeb('open_quick_switcher');
      },
    },
    {
      label: 'Reload Nebron',
      click: () => mainWindow && !mainWindow.isDestroyed() && mainWindow.reload(),
    },
    { type: 'separator' },
    {
      label: 'Desktop Settings',
      click: () => {
        focusMainWindow();
        dispatchToWeb('navigate', '/settings/desktop');
      },
    },
    {
      label: 'Check for Updates',
      click: async () => {
        focusMainWindow();
        try {
          const data = await fetchPlatformUpdate();
          if (data.status === 'force' || data.status === 'optional') {
            dispatchToWeb('show_update_modal', JSON.stringify(data));
            showNativeNotification(
              data.status === 'force' ? 'Required Nebron update' : 'Nebron update available',
              `Version ${data.latestVersion} is ready for Linux.`
            );
          } else {
            showNativeNotification(
              'Nebron is up to date',
              `Running v${app.getVersion()} (Chromium WebRTC).`
            );
          }
        } catch {
          showNativeNotification(
            'Update check failed',
            'Could not reach Nebron update server.'
          );
        }
      },
    },
    { type: 'separator' },
    {
      label: 'Quit Nebron',
      click: () => {
        isQuitting = true;
        app.quit();
      },
    },
  ]);
  tray.setContextMenu(menu);
  tray.on('click', () => focusMainWindow());
}

function registerIpc() {
  ipcMain.handle('nebron:win', (_event, action, value) => {
    if (!mainWindow || mainWindow.isDestroyed()) return false;
    switch (action) {
      case 'minimize':
        mainWindow.minimize();
        return true;
      case 'toggleMaximize':
        if (mainWindow.isMaximized()) mainWindow.unmaximize();
        else mainWindow.maximize();
        return mainWindow.isMaximized();
      case 'isMaximized':
        return mainWindow.isMaximized();
      case 'close':
        mainWindow.close();
        return true;
      case 'isFullscreen':
        return mainWindow.isFullScreen();
      case 'setFullscreen':
        mainWindow.setFullScreen(Boolean(value));
        return mainWindow.isFullScreen();
      default:
        return false;
    }
  });

  ipcMain.handle('nebron:invoke', async (_event, cmd, args) => {
    switch (cmd) {
      case 'active_game': {
        if (_event.sender !== mainWindow?.webContents ||
            _event.senderFrame !== _event.sender.mainFrame ||
            new URL(_event.senderFrame.url).origin !== DEFAULT_SERVER_URL) return null;
        const games = JSON.parse(await fs.promises.readFile(resourcePath('games.json'), 'utf8'));
        const run = require('node:util').promisify(require('node:child_process').execFile);
        const { stdout } = await run('/bin/ps', ['-x', '-o', 'comm='], { timeout: 3000 });
        for (const entry of stdout.split('\n')) {
          const name = path.basename(entry.trim()).toLowerCase().replace(/\.exe$/, '');
          if (Object.hasOwn(games, name)) return games[name];
        }
        return null;
      }
      case 'get_desktop_info':
        return { version: app.getVersion(), os: 'linux', arch: process.arch, engine: 'electron' };
      case 'get_desktop_settings':
        return settings;
      case 'save_desktop_settings': {
        const patch = args?.patch || {};
        if (patch.serverUrl !== undefined) settings.serverUrl = normalizeServerUrl(patch.serverUrl);
        if (patch.closeToTray !== undefined) settings.closeToTray = Boolean(patch.closeToTray);
        if (patch.startMinimized !== undefined) settings.startMinimized = Boolean(patch.startMinimized);
        if (patch.launchOnStartup !== undefined) settings.launchOnStartup = Boolean(patch.launchOnStartup);
        if (patch.muteShortcut !== undefined) settings.muteShortcut = String(patch.muteShortcut).trim();
        if (patch.deafenShortcut !== undefined) settings.deafenShortcut = String(patch.deafenShortcut).trim();
        if (patch.notificationsEnabled !== undefined) settings.notificationsEnabled = Boolean(patch.notificationsEnabled);
        if (patch.badgeOnTray !== undefined) settings.badgeOnTray = Boolean(patch.badgeOnTray);
        if (patch.zoomFactor !== undefined) {
          settings.zoomFactor = clampZoom(patch.zoomFactor);
          if (mainWindow && !mainWindow.isDestroyed()) {
            mainWindow.webContents.setZoomFactor(settings.zoomFactor);
          }
        }
        writeJson(SETTINGS_FILE, settings);
        registerShortcuts();
        refreshTray();
        return settings;
      }
      case 'set_zoom': {
        const z = clampZoom(args?.factor);
        settings.zoomFactor = z;
        writeJson(SETTINGS_FILE, settings);
        if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.setZoomFactor(z);
        return z;
      }
      case 'reload_app':
        if (mainWindow && !mainWindow.isDestroyed()) mainWindow.reload();
        return true;
      case 'focus_window':
        focusMainWindow();
        return true;
      case 'set_unread_badge': {
        const count = Number(args?.count) || 0;
        if (count !== unreadCount) {
          unreadCount = count;
          refreshTray();
        }
        return true;
      }
      case 'set_voice_active': {
        const active = Boolean(args?.active);
        if (active !== voiceActive) {
          voiceActive = active;
          refreshTray();
        }
        return true;
      }
      case 'show_native_notification':
        showNativeNotification(args?.title, args?.body);
        return true;
      case 'open_external_url':
      case 'plugin:opener|open_url': {
        const url = String(args?.url || '');
        if (url.startsWith('https://') || url.startsWith('http://')) {
          await shell.openExternal(url);
        }
        return true;
      }
      case 'open_desktop_settings':
        focusMainWindow();
        dispatchToWeb('navigate', '/settings/desktop');
        return true;
      case 'fetch_platform_update':
        return fetchPlatformUpdate();
      case 'check_for_updates': {
        const data = await fetchPlatformUpdate();
        return {
          available: data.status === 'optional' || data.status === 'force',
          version: data.latestVersion || null,
        };
      }
      case 'install_update':
        return false;
      case 'quit_app':
        isQuitting = true;
        app.quit();
        return true;
      default:
        return undefined;
    }
  });
}

function createWindow() {
  const savedBounds = readJson(WIN_STATE_FILE, {
    width: 1280,
    height: 820,
    maximized: false,
  });

  mainWindow = new BrowserWindow({
    width: Math.max(900, savedBounds.width || 1280),
    height: Math.max(600, savedBounds.height || 820),
    x: savedBounds.x,
    y: savedBounds.y,
    minWidth: 900,
    minHeight: 600,
    frame: false,
    backgroundColor: '#09090b',
    icon: resourcePath('icon.png'),
    show: !settings.startMinimized && !process.argv.includes('--minimized'),
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
      backgroundThrottling: false,
    },
  });

  if (savedBounds.maximized) mainWindow.maximize();
  mainWindow.webContents.setZoomFactor(clampZoom(settings.zoomFactor));

  const saveBounds = () => {
    if (!mainWindow || mainWindow.isDestroyed()) return;
    const isMax = mainWindow.isMaximized();
    const b = isMax ? mainWindow.getNormalBounds() : mainWindow.getBounds();
    writeJson(WIN_STATE_FILE, { ...b, maximized: isMax });
  };
  mainWindow.on('resize', saveBounds);
  mainWindow.on('move', saveBounds);

  mainWindow.on('close', (e) => {
    saveBounds();
    if (isQuitting) return;
    if (settings.closeToTray || voiceActive) {
      e.preventDefault();
      mainWindow.hide();
      if (voiceActive) {
        showNativeNotification(
          'Still connected to voice',
          'Nebron moved to the tray so your call stays active.'
        );
      }
    }
  });

  mainWindow.webContents.on('did-finish-load', () => {
    injectBridge();
  });

  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    if (url && isOAuthUrl(url)) {
      mainWindow.loadURL(stripSocialPopupParam(url));
      return { action: 'deny' };
    }
    if (url && (url.startsWith('https://') || url.startsWith('http://'))) {
      try {
        if (!isInternalHost(new URL(url).hostname)) {
          shell.openExternal(url);
          return { action: 'deny' };
        }
      } catch {
        // fall through
      }
    }
    return { action: 'allow' };
  });

  mainWindow.loadURL(normalizeServerUrl(settings.serverUrl));
}

// Single-instance lock + nebron:// deep link routing
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
} else {
  app.setAsDefaultProtocolClient('nebron');

  // Enable WebRTC / PipeWire screen capture smoothly on Linux Wayland & X11
  app.commandLine.appendSwitch('enable-features', 'WebRTCPipeWireCapturer');
  app.commandLine.appendSwitch('ignore-gpu-blocklist');

  app.on('second-instance', (_event, argv) => {
    focusMainWindow();
    for (const arg of argv) {
      const route = mapDeepLinkToPath(arg);
      if (route) dispatchToWeb('navigate', route);
    }
  });

  app.whenReady().then(() => {
    settings = readJson(SETTINGS_FILE, DEFAULT_SETTINGS);
    setupPermissionsAndMedia();
    registerIpc();
    registerShortcuts();
    createWindow();
    setupTray();

    for (const arg of process.argv) {
      const route = mapDeepLinkToPath(arg);
      if (route) {
        setTimeout(() => dispatchToWeb('navigate', route), 1500);
        break;
      }
    }
  });

  app.on('will-quit', () => {
    globalShortcut.unregisterAll();
  });
}
