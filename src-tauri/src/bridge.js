(function () {
  if (window.__NEBRON_DESKTOP__) return;

  const listeners = new Set();

  function getInvoke() {
    return window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  }

  function invokeSafe(cmd, args) {
    const fn = getInvoke();
    if (!fn) return Promise.resolve(undefined);
    return fn(cmd, args || {});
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

    // Built-in DOM shortcuts so tray & global keys work immediately with web-frontend
    if (action === 'toggle_mute') {
      const btn =
        document.querySelector('[aria-label="Mute microphone"], [aria-label="Unmute microphone"]') ||
        document.querySelector('[data-testid="voice-mute-btn"]');
      if (btn && btn instanceof HTMLElement) btn.click();
    } else if (action === 'toggle_deafen') {
      const btn =
        document.querySelector('[aria-label="Deafen audio"], [aria-label="Undeafen audio"]') ||
        document.querySelector('[data-testid="voice-deafen-btn"]');
      if (btn && btn instanceof HTMLElement) btn.click();
    } else if (action === 'ptt_down') {
      const muteBtn = document.querySelector('[aria-label="Unmute microphone"]');
      if (muteBtn && muteBtn instanceof HTMLElement) muteBtn.click();
    } else if (action === 'ptt_up') {
      const unmuteBtn = document.querySelector('[aria-label="Mute microphone"]');
      if (unmuteBtn && unmuteBtn instanceof HTMLElement) unmuteBtn.click();
    } else if (action === 'open_quick_switcher') {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
    } else if (action === 'navigate' && typeof payload === 'string' && payload.startsWith('/')) {
      window.location.href = payload;
    }
  };

  window.__NEBRON_DESKTOP__ = {
    isDesktop: true,
    version: '1.0.0',
    platform: navigator.platform || 'desktop',
    getSettings: () => invokeSafe('get_desktop_settings'),
    saveSettings: (patch) => invokeSafe('save_desktop_settings', { patch }),
    setUnreadBadge: (count) => invokeSafe('set_unread_badge', { count: Number(count) || 0 }),
    setVoiceActive: (active) => invokeSafe('set_voice_active', { active: Boolean(active) }),
    showNotification: (title, body) =>
      invokeSafe('show_native_notification', { title: String(title || 'Nebron'), body: String(body || '') }),
    openExternal: (url) => invokeSafe('open_external_url', { url: String(url || '') }),
    openSettings: () => invokeSafe('open_desktop_settings'),
    checkForUpdates: () => invokeSafe('check_for_updates'),
    installUpdate: () => invokeSafe('install_update'),
    onAction: (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
  };

  // Sync unread count from document.title (e.g. "(3) Nebron") to native tray tooltip & badge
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

  // Open non-Nebron target="_blank" links safely in the user's system browser
  document.addEventListener(
    'click',
    (e) => {
      const anchor = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!anchor) return;
      const href = anchor.getAttribute('href') || '';
      if (!/^https?:\/\//i.test(href)) return;
      try {
        const host = new URL(href).hostname.toLowerCase();
        const isInternal =
          host === 'nebron.live' ||
          host.endsWith('.nebron.live') ||
          host === 'auth.zenuxs.in' ||
          host === 'api.auth.zenuxs.in';
        if (!isInternal) {
          e.preventDefault();
          invokeSafe('open_external_url', { url: href }).catch(() => undefined);
        }
      } catch (_err) {
        // Ignore malformed URLs
      }
    },
    true
  );

  // Track active VC state so accidental close minimizes to tray instead of dropping the call
  const syncVoiceActive = () => {
    const hasVc =
      Boolean(sessionStorage.getItem('nebron:active-voice')) ||
      Boolean(document.querySelector('[aria-label="Leave voice channel"]'));
    invokeSafe('set_voice_active', { active: hasVc }).catch(() => undefined);
  };
  setInterval(syncVoiceActive, 3000);
})();
