(function () {
  if (window.__NEBRON_DESKTOP__) return;

  const listeners = new Set();
  let pttActivated = false;
  let currentZoom = 1.0;
  let voiceActiveState = false;

  function getInvoke() {
    return window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  }

  function getCurrentWin() {
    try {
      return (
        window.__TAURI__ &&
        window.__TAURI__.window &&
        typeof window.__TAURI__.window.getCurrentWindow === 'function'
          ? window.__TAURI__.window.getCurrentWindow()
          : null
      );
    } catch (_err) {
      return null;
    }
  }

  function winMinimize() {
    const w = getCurrentWin();
    if (w && typeof w.minimize === 'function') {
      return w.minimize().catch(() => invokeSafe('plugin:window|minimize'));
    }
    return invokeSafe('plugin:window|minimize').catch(() => invokeSafe('window_minimize'));
  }

  function winToggleMaximize() {
    const w = getCurrentWin();
    if (w && typeof w.toggleMaximize === 'function') {
      return w.toggleMaximize().catch(() => invokeSafe('plugin:window|toggle_maximize'));
    }
    return invokeSafe('plugin:window|toggle_maximize').catch(() =>
      invokeSafe('window_toggle_maximize')
    );
  }

  function winClose() {
    const w = getCurrentWin();
    if (w && typeof w.close === 'function') {
      return w.close().catch(() => invokeSafe('plugin:window|close'));
    }
    return invokeSafe('plugin:window|close').catch(() => invokeSafe('window_close'));
  }

  function winStartDrag() {
    const w = getCurrentWin();
    if (w && typeof w.startDragging === 'function') {
      return w.startDragging().catch(() => invokeSafe('plugin:window|start_dragging'));
    }
    return invokeSafe('plugin:window|start_dragging').catch(() => invokeSafe('window_start_drag'));
  }

  async function winToggleFullscreen() {
    const w = getCurrentWin();
    if (w && typeof w.isFullscreen === 'function' && typeof w.setFullscreen === 'function') {
      try {
        const fs = await w.isFullscreen();
        await w.setFullscreen(!fs);
        document.documentElement.toggleAttribute('data-nebron-fullscreen', !fs);
        return !fs;
      } catch (_err) {
        // Fallback below
      }
    }
    try {
      const fs = Boolean(await invokeSafe('plugin:window|is_fullscreen'));
      await invokeSafe('plugin:window|set_fullscreen', { value: !fs });
      document.documentElement.toggleAttribute('data-nebron-fullscreen', !fs);
      return !fs;
    } catch (_err) {
      return false;
    }
  }

  function invokeSafe(cmd, args) {
    const fn = getInvoke();
    if (!fn) return Promise.resolve(undefined);
    return fn(cmd, args || {});
  }

  function isInternalHost(hostname) {
    const host = (hostname || '').toLowerCase();
    return (
      host === 'nebron.live' ||
      host.endsWith('.nebron.live') ||
      host === 'auth.zenuxs.in' ||
      host === 'api.auth.zenuxs.in' ||
      host === 'account.zenuxs.in'
    );
  }

  function isExternalHttpUrl(raw) {
    if (!raw || typeof raw !== 'string' || !/^https?:\/\//i.test(raw)) return false;
    try {
      return !isInternalHost(new URL(raw).hostname);
    } catch (_err) {
      return false;
    }
  }

  function isOAuthPopup(url, target) {
    const t = String(target || '').toLowerCase();
    if (t.startsWith('zenux_social_') || t.startsWith('zenux_connect_') || t.includes('oauth')) {
      return true;
    }
    if (!url || typeof url !== 'string' || !/^https?:\/\//i.test(url)) return false;
    try {
      const parsed = new URL(url);
      const h = parsed.hostname.toLowerCase();
      const p = parsed.pathname.toLowerCase();
      if (h === 'api.auth.zenuxs.in' && (p.includes('/social/') || p.includes('/oauth/'))) return true;
      if (h === 'accounts.google.com') return true;
      if (h === 'github.com' && p.startsWith('/login/oauth')) return true;
      if (h === 'discord.com' && p.startsWith('/oauth2')) return true;
      return false;
    } catch (_err) {
      return false;
    }
  }

  function stripSocialPopupParam(rawUrl) {
    try {
      const outer = new URL(rawUrl, window.location.origin);
      const nested = outer.searchParams.get('redirect');
      if (nested && nested.includes('social_popup=')) {
        const inner = new URL(nested, window.location.origin);
        inner.searchParams.delete('social_popup');
        outer.searchParams.set('redirect', inner.pathname + inner.search + inner.hash);
        return outer.toString();
      }
      return outer.toString();
    } catch (_err) {
      return rawUrl;
    }
  }

  function applyZoomDelta(delta) {
    const next = Math.min(1.5, Math.max(0.7, Math.round((currentZoom + delta) * 20) / 20));
    currentZoom = next;
    invokeSafe('set_zoom', { factor: next }).catch(() => undefined);
  }

  function resetZoom() {
    currentZoom = 1.0;
    invokeSafe('set_zoom', { factor: 1.0 }).catch(() => undefined);
  }

  function clickFirst(selector) {
    const btn = document.querySelector(selector);
    if (btn && btn instanceof HTMLElement) {
      btn.click();
      return true;
    }
    return false;
  }

  async function getCacheStats() {
    if (!('caches' in window)) return { caches: 0, entries: 0 };
    try {
      const keys = await caches.keys();
      let entries = 0;
      for (const k of keys) {
        if (k.startsWith('nebron-desktop-')) {
          const c = await caches.open(k);
          entries += (await c.keys()).length;
        }
      }
      return { caches: keys.filter((k) => k.startsWith('nebron-desktop-')).length, entries };
    } catch (_err) {
      return { caches: 0, entries: 0 };
    }
  }

  async function clearCache() {
    if ('caches' in window) {
      try {
        const keys = await caches.keys();
        await Promise.all(keys.filter((k) => k.startsWith('nebron-desktop-')).map((k) => caches.delete(k)));
      } catch (_err) {
        // Ignore cache clear failures
      }
    }
    if (navigator.serviceWorker && navigator.serviceWorker.controller) {
      try {
        navigator.serviceWorker.controller.postMessage({ type: 'CLEAR_CACHE' });
      } catch (_err) {
        // Ignore postMessage failures
      }
    }
    return true;
  }

  // Mark document for desktop-specific CSS rules (only on remote web app, not local splash)
  const isRemoteApp = isInternalHost(window.location.hostname);
  if (isRemoteApp) {
    document.documentElement.setAttribute('data-nebron-desktop', 'true');
  }

  // Inject native desktop CSS stylesheet
  const injectCss = () => {
    if (!isRemoteApp || !window.__NEBRON_DESKTOP_CSS__) return;
    if (document.getElementById('nebron-desktop-css')) return;
    const style = document.createElement('style');
    style.id = 'nebron-desktop-css';
    style.textContent = window.__NEBRON_DESKTOP_CSS__;
    (document.head || document.documentElement).appendChild(style);
  };

  // Mount sleek 34px frameless custom titlebar
  const mountTitlebar = () => {
    if (!isRemoteApp || document.getElementById('nebron-titlebar')) return;
    if (!document.body) return;

    const tb = document.createElement('div');
    tb.id = 'nebron-titlebar';
    tb.innerHTML =
      '<div class="ntb-left">' +
      '  <div class="ntb-brand" data-drag="1"><span class="ntb-dot"></span><span>Nebron</span></div>' +
      '  <button class="ntb-btn" id="ntb-back" title="Back (Alt+←)" aria-label="Back">' +
      '    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>' +
      '  </button>' +
      '  <button class="ntb-btn" id="ntb-fwd" title="Forward (Alt+→)" aria-label="Forward">' +
      '    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>' +
      '  </button>' +
      '  <button class="ntb-btn" id="ntb-reload" title="Reload (Ctrl+R)" aria-label="Reload">' +
      '    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/></svg>' +
      '  </button>' +
      '</div>' +
      '<div class="ntb-center" data-drag="1">' +
      '  <span id="ntb-title">Nebron</span>' +
      '  <span class="ntb-vc-pill" id="ntb-vc-pill"><span class="ntb-vc-dot"></span>In Voice</span>' +
      '</div>' +
      '<div class="ntb-right">' +
      '  <button class="ntb-btn" id="ntb-settings" title="Desktop Settings" aria-label="Desktop Settings">' +
      '    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>' +
      '  </button>' +
      '  <button class="ntb-btn ntb-win" id="ntb-min" title="Minimize" aria-label="Minimize">' +
      '    <svg width="11" height="11" viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.3"><line x1="1" y1="6" x2="11" y2="6"/></svg>' +
      '  </button>' +
      '  <button class="ntb-btn ntb-win" id="ntb-max" title="Maximize" aria-label="Maximize">' +
      '    <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="1.5" y="1.5" width="9" height="9" rx="1"/></svg>' +
      '  </button>' +
      '  <button class="ntb-btn ntb-win ntb-close" id="ntb-close" title="Close" aria-label="Close">' +
      '    <svg width="11" height="11" viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.3"><line x1="2" y1="2" x2="10" y2="10"/><line x1="10" y1="2" x2="2" y2="10"/></svg>' +
      '  </button>' +
      '</div>';

    document.body.prepend(tb);

    // Drag & double-click maximize (use built-in Tauri window API so remote ACL always allows it)
    tb.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      if (e.target && e.target.closest && e.target.closest('button')) return;
      winStartDrag();
    });
    tb.addEventListener('dblclick', (e) => {
      if (e.target && e.target.closest && e.target.closest('button')) return;
      winToggleMaximize();
    });

    const on = (id, fn) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.addEventListener('mousedown', (e) => e.stopPropagation());
      el.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        fn();
      });
    };
    on('ntb-back', () => window.history.back());
    on('ntb-fwd', () => window.history.forward());
    on('ntb-reload', () => window.location.reload());
    on('ntb-settings', () => {
      window.location.href = '/settings/desktop';
    });
    on('ntb-min', () => winMinimize());
    on('ntb-max', () => winToggleMaximize());
    on('ntb-close', () => winClose());

    // Safety guard: never show duplicate window controls if OS decorations are active
    const w = getCurrentWin();
    if (w && typeof w.isDecorated === 'function') {
      w.isDecorated()
        .then((decorated) => {
          if (decorated) tb.classList.add('ntb-hide-win');
        })
        .catch(() => undefined);
    }
  };

  // Mount native-style dark right-click context menu
  const mountContextMenu = () => {
    if (!isRemoteApp || document.getElementById('nebron-ctx-menu')) return;
    if (!document.body) return;

    const menu = document.createElement('div');
    menu.id = 'nebron-ctx-menu';
    document.body.appendChild(menu);

    const closeMenu = () => menu.classList.remove('open');
    document.addEventListener('click', closeMenu, true);
    document.addEventListener('scroll', closeMenu, true);
    window.addEventListener('blur', closeMenu);
    window.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') closeMenu();
    });

    const addItem = (label, hint, action, danger) => {
      const btn = document.createElement('button');
      btn.className = 'ncm-item' + (danger ? ' danger' : '');
      btn.type = 'button';
      const left = document.createElement('span');
      left.textContent = label;
      btn.appendChild(left);
      if (hint) {
        const right = document.createElement('span');
        right.className = 'ncm-hint';
        right.textContent = hint;
        btn.appendChild(right);
      }
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        closeMenu();
        action();
      });
      menu.appendChild(btn);
    };
    const addSep = () => {
      const sep = document.createElement('div');
      sep.className = 'ncm-sep';
      menu.appendChild(sep);
    };

    document.addEventListener(
      'contextmenu',
      (e) => {
        if (!isInternalHost(window.location.hostname)) return;
        e.preventDefault();
        menu.innerHTML = '';

        const target = e.target instanceof HTMLElement ? e.target : null;
        const anchor = target && target.closest ? target.closest('a[href]') : null;
        const editable =
          target &&
          (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);
        const selection = String(window.getSelection ? window.getSelection() : '').trim();

        if (editable) {
          addItem('Cut', 'Ctrl+X', () => document.execCommand('cut'));
          addItem('Copy', 'Ctrl+C', () => document.execCommand('copy'));
          addItem('Paste', 'Ctrl+V', async () => {
            try {
              const text = await navigator.clipboard.readText();
              if (text) document.execCommand('insertText', false, text);
            } catch (_err) {
              document.execCommand('paste');
            }
          });
          addItem('Select All', 'Ctrl+A', () => {
            if (target && typeof target.select === 'function') target.select();
          });
          addSep();
        } else {
          if (selection) {
            addItem('Copy', 'Ctrl+C', () => navigator.clipboard.writeText(selection).catch(() => undefined));
            addSep();
          }
          if (anchor) {
            const href = anchor.getAttribute('href') || '';
            const fullUrl = href.startsWith('http') ? href : new URL(href, window.location.origin).href;
            addItem('Open Link in Browser', '', () =>
              invokeSafe('open_external_url', { url: fullUrl }).catch(() => undefined)
            );
            addItem('Copy Link Address', '', () =>
              navigator.clipboard.writeText(fullUrl).catch(() => undefined)
            );
            addSep();
          }
        }

        if (voiceActiveState) {
          addItem('Toggle Mute', '', () =>
            window.__NEBRON_DESKTOP_DISPATCH__('toggle_mute', null)
          );
          addItem('Toggle Deafen', '', () =>
            window.__NEBRON_DESKTOP_DISPATCH__('toggle_deafen', null)
          );
          addItem('Leave Voice / Call', '', () =>
            window.__NEBRON_DESKTOP_DISPATCH__('leave_voice', null),
            true
          );
          addSep();
        }

        addItem('Back', 'Alt+←', () => window.history.back());
        addItem('Forward', 'Alt+→', () => window.history.forward());
        addItem('Reload', 'Ctrl+R', () => window.location.reload());
        addSep();
        addItem('Desktop Settings', '', () => {
          window.location.href = '/settings/desktop';
        });
        addItem('Clear Local Cache', '', async () => {
          await clearCache();
          window.location.reload();
        });

        menu.classList.add('open');
        const mw = menu.offsetWidth || 200;
        const mh = menu.offsetHeight || 220;
        const x = Math.min(e.clientX, window.innerWidth - mw - 8);
        const y = Math.min(e.clientY, window.innerHeight - mh - 8);
        menu.style.left = Math.max(8, x) + 'px';
        menu.style.top = Math.max(38, y) + 'px';
      },
      false
    );
  };

  // Register desktop asset-caching Service Worker (no-op if not yet deployed on origin)
  const registerCacheWorker = () => {
    if (!isRemoteApp || !('serviceWorker' in navigator)) return;
    navigator.serviceWorker
      .register('/sw-desktop.js', { scope: '/' })
      .catch(() => undefined);
  };

  // Idle route prefetcher so clicking Spaces / Chat / Reels feels instant
  const prefetchCoreRoutes = () => {
    if (!isRemoteApp) return;
    const routes = ['/spaces', '/chat', '/reels', '/explore', '/calls', '/settings'];
    const run = () => {
      for (const r of routes) {
        if (document.querySelector(`link[rel="prefetch"][href="${r}"]`)) continue;
        const link = document.createElement('link');
        link.rel = 'prefetch';
        link.href = r;
        document.head && document.head.appendChild(link);
      }
    };
    if ('requestIdleCallback' in window) {
      window.requestIdleCallback(run, { timeout: 2500 });
    } else {
      setTimeout(run, 1500);
    }
  };

  // Receive actions pushed from Rust (tray menu, global hotkeys, deep links)
  window.__NEBRON_DESKTOP_DISPATCH__ = function (action, payload) {
    for (const cb of listeners) {
      try {
        cb(action, payload);
      } catch (_err) {
        // Isolate listener errors
      }
    }

    if (action === 'toggle_mute') {
      clickFirst(
        '[aria-label="Mute microphone"], [aria-label="Unmute microphone"], [data-testid="voice-mute-btn"]'
      );
    } else if (action === 'toggle_deafen') {
      clickFirst(
        '[aria-label="Deafen audio"], [aria-label="Undeafen audio"], [aria-label="Mute speaker"], [aria-label="Unmute speaker"], [data-testid="voice-deafen-btn"]'
      );
    } else if (action === 'leave_voice') {
      clickFirst(
        '[aria-label="Leave voice channel"], [aria-label="Leave group call"], [aria-label="End call"]'
      );
    } else if (action === 'ptt_down') {
      if (!pttActivated && clickFirst('[aria-label="Unmute microphone"]')) {
        pttActivated = true;
      }
    } else if (action === 'ptt_up') {
      if (pttActivated) {
        pttActivated = false;
        clickFirst('[aria-label="Mute microphone"]');
      }
    } else if (action === 'open_quick_switcher') {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
    } else if (action === 'navigate' && typeof payload === 'string' && payload.startsWith('/')) {
      window.location.href = payload;
    }
  };

  window.__NEBRON_DESKTOP__ = {
    isDesktop: true,
    version: window.__NEBRON_DESKTOP_VERSION__ || '1.0.0',
    platform: navigator.platform || 'desktop',
    getSettings: () => invokeSafe('get_desktop_settings'),
    saveSettings: (patch) =>
      invokeSafe('save_desktop_settings', { patch }).then((res) => {
        if (res && typeof res.zoomFactor === 'number') {
          currentZoom = res.zoomFactor;
        }
        return res;
      }),
    setZoom: (factor) =>
      invokeSafe('set_zoom', { factor: Number(factor) || 1.0 }).then((z) => {
        if (typeof z === 'number') currentZoom = z;
        return z;
      }),
    reload: () => invokeSafe('reload_app'),
    focusWindow: () => invokeSafe('focus_window'),
    minimize: () => winMinimize(),
    toggleMaximize: () => winToggleMaximize(),
    toggleFullscreen: () => winToggleFullscreen(),
    closeWindow: () => winClose(),
    startDrag: () => winStartDrag(),
    getCacheStats,
    clearCache,
    setUnreadBadge: (count) => invokeSafe('set_unread_badge', { count: Number(count) || 0 }),
    setVoiceActive: (active) => invokeSafe('set_voice_active', { active: Boolean(active) }),
    showNotification: (title, body) =>
      invokeSafe('show_native_notification', {
        title: String(title || 'Nebron'),
        body: String(body || ''),
      }),
    openExternal: (url) => {
      const target = String(url || '');
      return invokeSafe('open_external_url', { url: target }).catch(() =>
        invokeSafe('plugin:opener|open_url', { url: target })
      );
    },
    openSettings: () => invokeSafe('open_desktop_settings'),
    checkForUpdates: () => invokeSafe('check_for_updates'),
    installUpdate: () => invokeSafe('install_update'),
    onAction: (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
  };

  // Seed initial zoom factor from saved settings
  invokeSafe('get_desktop_settings')
    .then((s) => {
      if (s && typeof s.zoomFactor === 'number') {
        currentZoom = s.zoomFactor;
      }
    })
    .catch(() => undefined);

  // Route web Notification API calls cleanly through native OS notifications
  if (typeof window.Notification === 'function') {
    const NativeWebNotification = window.Notification;
    function DesktopNotification(title, options) {
      const opts = options || {};
      const body = opts.body ? String(opts.body) : '';
      this.title = String(title || 'Nebron');
      this.body = body;
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      this.onshow = null;
      this.close = () => {
        if (typeof this.onclose === 'function') this.onclose();
      };
      invokeSafe('show_native_notification', { title: this.title, body })
        .then(() => {
          if (typeof this.onshow === 'function') this.onshow();
        })
        .catch(() => undefined);
    }
    DesktopNotification.permission = 'granted';
    DesktopNotification.maxActions = NativeWebNotification.maxActions || 2;
    DesktopNotification.requestPermission = (cb) => {
      if (typeof cb === 'function') cb('granted');
      return Promise.resolve('granted');
    };
    try {
      window.Notification = DesktopNotification;
    } catch (_err) {
      // Some webviews mark Notification read-only
    }
  }

  // Intercept window.open: keep OAuth popups in-app, open other external links in system browser
  const nativeWindowOpen = window.open.bind(window);
  window.open = function (url, target, features) {
    if (url && isOAuthPopup(url, target)) {
      window.location.href = stripSocialPopupParam(String(url));
      return window;
    }
    if (isExternalHttpUrl(url)) {
      invokeSafe('open_external_url', { url }).catch(() =>
        invokeSafe('plugin:opener|open_url', { url }).catch(() => undefined)
      );
      return null;
    }
    return nativeWindowOpen(url, target, features);
  };

  // Desktop keyboard shortcuts: zoom, reload, and history navigation
  window.addEventListener(
    'keydown',
    (e) => {
      const mod = e.ctrlKey || e.metaKey;
      const target = e.target;
      const inEditable =
        target instanceof HTMLElement &&
        (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);

      if (mod && (e.key === '=' || e.key === '+')) {
        e.preventDefault();
        applyZoomDelta(0.1);
      } else if (mod && e.key === '-') {
        e.preventDefault();
        applyZoomDelta(-0.1);
      } else if (mod && e.key === '0') {
        e.preventDefault();
        resetZoom();
      } else if (e.key === 'F11') {
        e.preventDefault();
        winToggleFullscreen();
      } else if (e.key === 'F5' || (mod && (e.key === 'r' || e.key === 'R'))) {
        e.preventDefault();
        window.location.reload();
      } else if (!inEditable && e.altKey && e.key === 'ArrowLeft') {
        e.preventDefault();
        window.history.back();
      } else if (!inEditable && e.altKey && e.key === 'ArrowRight') {
        e.preventDefault();
        window.history.forward();
      }
    },
    true
  );

  // Sync unread count + title into native tray & custom titlebar
  let lastCount = -1;
  const syncBadgeFromTitle = () => {
    const raw = document.title || 'Nebron';
    const match = raw.match(/^\((\d+)\+?\)/);
    const count = match ? parseInt(match[1], 10) : 0;
    const tbTitle = document.getElementById('ntb-title');
    if (tbTitle) tbTitle.textContent = raw;
    if (count !== lastCount) {
      lastCount = count;
      invokeSafe('set_unread_badge', { count }).catch(() => undefined);
    }
  };

  const titleObserver = new MutationObserver(syncBadgeFromTitle);
  const attachTitleObserver = () => {
    const titleEl = document.querySelector('title');
    if (titleEl) {
      titleObserver.observe(titleEl, { childList: true, characterData: true, subtree: true });
      syncBadgeFromTitle();
    }
  };

  // Mount native desktop chrome immediately when DOM is ready
  const bootChrome = () => {
    injectCss();
    mountTitlebar();
    mountContextMenu();
    attachTitleObserver();
    registerCacheWorker();
    prefetchCoreRoutes();
  };

  injectCss();
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bootChrome);
  } else {
    bootChrome();
  }

  // Open non-Nebron links safely in the user's system browser (only while on Nebron itself)
  document.addEventListener(
    'click',
    (e) => {
      if (!isInternalHost(window.location.hostname)) return;
      const anchor = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!anchor) return;
      const href = anchor.getAttribute('href') || '';
      if (isExternalHttpUrl(href) && !isOAuthPopup(href, anchor.getAttribute('target'))) {
        e.preventDefault();
        invokeSafe('open_external_url', { url: href }).catch(() =>
          invokeSafe('plugin:opener|open_url', { url: href }).catch(() => undefined)
        );
      }
    },
    true
  );

  // Track active VC & DM/group call state (syncs tray + custom titlebar pill)
  const syncVoiceActive = () => {
    const hasVc =
      Boolean(sessionStorage.getItem('nebron:active-voice')) ||
      Boolean(
        document.querySelector(
          '[aria-label="Leave voice channel"], [aria-label="Leave group call"], [aria-label="End call"]'
        )
      );
    voiceActiveState = hasVc;
    const pill = document.getElementById('ntb-vc-pill');
    if (pill) pill.classList.toggle('active', hasVc);
    invokeSafe('set_voice_active', { active: hasVc }).catch(() => undefined);
  };
  syncVoiceActive();
  setInterval(syncVoiceActive, 3000);
})();
