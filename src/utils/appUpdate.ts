// In-app updates for the main app: looks at the newest GitHub release and, when
// it is newer than this build, installs it. Android hands the APK to the system
// installer, the Windows app replaces its own exe and restarts, and iPhone (a
// sideloaded IPA, which an app cannot install itself) opens the release page.
// Downloads are checked against the checksum GitHub publishes, natively.
import { Capacitor, registerPlugin } from '@capacitor/core';

const LATEST_API = 'https://api.github.com/repos/zaxslikesu456-ship-it/FRF-Music/releases/latest';
export const RELEASE_PAGE = 'https://github.com/zaxslikesu456-ship-it/FRF-Music/releases/latest';

export type UpdatePlatform = 'android' | 'windows' | 'ios';

export interface AppUpdate {
  version: string;
  url: string;
  sha256: string;
  size: number;
}

interface AppUpdatePlugin {
  install(options: { url: string; sha256: string; size: number }): Promise<void>;
  addListener(event: 'progress', handler: (data: { percent: number }) => void): Promise<{ remove(): Promise<void> }>;
}

const Native = registerPlugin<AppUpdatePlugin>('AppUpdate');

type Invoke = (cmd: string, args?: unknown) => Promise<unknown>;
const tauriInvoke = (): Invoke | undefined =>
  (window as unknown as { __TAURI_INTERNALS__?: { invoke?: Invoke } }).__TAURI_INTERNALS__?.invoke;

/** Where an update can be offered; null in a plain browser. */
export function updatePlatform(): UpdatePlatform | null {
  if (Capacitor.isNativePlatform()) {
    const p = Capacitor.getPlatform();
    return p === 'android' || p === 'ios' ? p : null;
  }
  return tauriInvoke() && /Windows/i.test(navigator.userAgent) ? 'windows' : null;
}

function isNewer(found: string, current: string): boolean {
  const a = found.split('.').map(Number);
  const b = current.split('.').map(Number);
  for (let i = 0; i < 3; i++) {
    if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
  }
  return false;
}

const FILE_FOR: Record<UpdatePlatform, string> = {
  android: '-android.apk',
  windows: '-windows.exe',
  ios: 'iphone-unsigned.ipa',
};

/** The newer release for this device, or null. Offline or GitHub busy: null. */
export async function findUpdate(): Promise<AppUpdate | null> {
  const platform = updatePlatform();
  if (!platform) return null;
  try {
    const res = await fetch(LATEST_API, { headers: { Accept: 'application/vnd.github+json' } });
    if (!res.ok) return null;
    const release = (await res.json()) as {
      name?: string;
      assets?: Array<{ name: string; browser_download_url: string; digest?: string; size: number }>;
    };
    const version = /(\d+\.\d+\.\d+)\s*$/.exec(release.name || '')?.[1];
    if (!version || !isNewer(version, __APP_VERSION__)) return null;
    // A release still being uploaded may not have this device's file yet.
    const asset = release.assets?.find(a => a.name.endsWith(FILE_FOR[platform]));
    if (!asset) return null;
    const sha256 = asset.digest?.startsWith('sha256:') ? asset.digest.slice(7) : '';
    if (platform !== 'ios' && !sha256) return null;
    return { version, url: asset.browser_download_url, sha256, size: asset.size };
  } catch {
    return null;
  }
}

/** Downloads and installs. On Windows the app restarts; on Android the installer opens. */
export async function installUpdate(update: AppUpdate, onProgress: (percent: number) => void): Promise<void> {
  const platform = updatePlatform();
  const options = { url: update.url, sha256: update.sha256, size: update.size };
  if (platform === 'android') {
    const listener = await Native.addListener('progress', d => onProgress(d.percent));
    try {
      await Native.install(options);
    } finally {
      void listener.remove();
    }
  } else if (platform === 'windows') {
    await tauriInvoke()!('install_update', options);
  } else {
    window.open(RELEASE_PAGE, '_blank');
  }
}
