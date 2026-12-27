const { contextBridge, ipcRenderer } = require('electron');

// Expose a thin Tauri-compatible bridge so src-tauri/src/bridge.js works identically on Linux Electron
contextBridge.exposeInMainWorld('__TAURI__', {
  core: {
    invoke: (cmd, args) => ipcRenderer.invoke('nebron:invoke', cmd, args || {}),
  },
  window: {
    getCurrentWindow: () => ({
      minimize: () => ipcRenderer.invoke('nebron:win', 'minimize'),
      toggleMaximize: () => ipcRenderer.invoke('nebron:win', 'toggleMaximize'),
      isMaximized: () => ipcRenderer.invoke('nebron:win', 'isMaximized'),
      close: () => ipcRenderer.invoke('nebron:win', 'close'),
      startDragging: () => Promise.resolve(),
      isDecorated: () => Promise.resolve(false),
      isFullscreen: () => ipcRenderer.invoke('nebron:win', 'isFullscreen'),
      setFullscreen: (value) => ipcRenderer.invoke('nebron:win', 'setFullscreen', Boolean(value)),
    }),
  },
});

contextBridge.exposeInMainWorld('__NEBRON_DESKTOP_ENGINE__', 'electron-chromium');

ipcRenderer.on('nebron:dispatch', (_event, action, payload) => {
  try {
    if (typeof window.__NEBRON_DESKTOP_DISPATCH__ === 'function') {
      window.__NEBRON_DESKTOP_DISPATCH__(action, payload);
    }
  } catch {
    // Isolate listener errors
  }
});
