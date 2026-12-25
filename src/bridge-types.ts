export interface DesktopSettings {
  serverUrl: string;
  closeToTray: boolean;
  startMinimized: boolean;
  launchOnStartup: boolean;
  pttShortcut: string;
  muteShortcut: string;
  deafenShortcut: string;
  notificationsEnabled: boolean;
}

export interface NebronDesktopBridge {
  isDesktop: true;
  version: string;
  platform: string;
  getSettings: () => Promise<DesktopSettings>;
  saveSettings: (settings: Partial<DesktopSettings>) => Promise<DesktopSettings>;
  setUnreadBadge: (count: number) => Promise<void>;
  setVoiceActive: (active: boolean) => Promise<void>;
  showNotification: (title: string, body: string) => Promise<void>;
  openExternal: (url: string) => Promise<void>;
  openSettings: () => Promise<void>;
  checkForUpdates: () => Promise<{ available: boolean; version?: string }>;
  installUpdate: () => Promise<boolean>;
  onAction: (cb: (action: string, payload?: unknown) => void) => () => void;
}

declare global {
  interface Window {
    __NEBRON_DESKTOP__?: NebronDesktopBridge;
  }
}
