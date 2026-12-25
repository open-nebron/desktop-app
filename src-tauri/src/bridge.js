(function () {
  if (window.__NEBRON_DESKTOP__) return;

  const listeners = new Set();
  let pttActivated = false;
  let currentZoom = 1.0;

  function getInvoke() {
    return window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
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
    setUnreadBadge: (count) => invokeSafe('set_unread_badge', { count: Number(count) || 0 }),
    setVoiceActive: (active) => invokeSafe('set_voice_active', { active: Boolean(active) }),
    showNotification: (title, body) =>
      invokeSafe('show_native_notification', { title: String(title || 'Nebron'), body: String(body || '') }),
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

  // Intercept window.open: keep OAuth popups in-app (same tab), open other external links in system browser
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

  const nativeWindowOpen = window.open.bind(window);
  window.open = function (url, target, features) {
    if (url && isOAuthPopup(url, target)) {
      window.location.href = stripSocialPopupParam(String(url));
      return window;
    }
    if (isExternalHttpUrl(url)) {
      invokeSafe('open_external_url', { url }).catch(() => undefined);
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

  // Sync unread count from document.title (e.g. "(3) Nebron") to native tray badge & tooltip
  let lastCount = -1;
  const syncBadgeFromTitle = () => {
    const match = (document.title || '').match(/^\((\d+)\+?\)/);
    const count = match ? parseInt(match[1], 10) : 0;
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
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', attachTitleObserver);
  } else {
    attachTitleObserver();
  }

  // Open non-Nebron links safely in the user's system browser (only while on Nebron itself, never mid-OAuth)
  document.addEventListener(
    'click',
    (e) => {
      if (!isInternalHost(window.location.hostname)) return;
      const anchor = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!anchor) return;
      const href = anchor.getAttribute('href') || '';
      if (isExternalHttpUrl(href) && !isOAuthPopup(href, anchor.getAttribute('target'))) {
        e.preventDefault();
        invokeSafe('open_external_url', { url: href }).catch(() => undefined);
      }
    },
    true
  );

  // Track active VC & DM/group call state so closing minimizes to tray instead of dropping calls
  const syncVoiceActive = () => {
    const hasVc =
      Boolean(sessionStorage.getItem('nebron:active-voice')) ||
      Boolean(
        document.querySelector(
          '[aria-label="Leave voice channel"], [aria-label="Leave group call"], [aria-label="End call"]'
        )
      );
    invokeSafe('set_voice_active', { active: hasVc }).catch(() => undefined);
  };
  syncVoiceActive();
  setInterval(syncVoiceActive, 3000);
})();
