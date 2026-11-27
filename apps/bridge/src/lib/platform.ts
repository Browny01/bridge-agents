import { isTauri } from '@tauri-apps/api/core';
const ua = navigator.userAgent;
export const isIOS =
  /iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
export const isAndroid = /Android/.test(ua);
export const isMobile = isIOS || isAndroid;
export const isMac = !isMobile && /Macintosh|Mac OS X/.test(ua);
export const isDesktopApp = isTauri() && !isMobile;
/** Mark the document so CSS can adapt chrome without sniffing in every component. */
export function applyPlatform() {
  const root = document.documentElement;
  root.dataset.platform = isIOS ? 'ios' : isAndroid ? 'android' : isMac ? 'mac' : 'other';
  root.dataset.native = String(isTauri());
  // Overlay title bar: the web view draws under the macOS traffic lights.
  root.dataset.titlebar = String(isTauri() && isMac);
  if (isTauri() && isMac) {
    void import('@tauri-apps/api/window')
      .then(async ({ getCurrentWindow }) => {
        const win = getCurrentWindow();
        const sync = async () => {
          root.dataset.fullscreen = String(await win.isFullscreen());
        };
        await sync();
        await win.onResized(() => void sync());
      })
      .catch(() => {});
  }
  // Keep the layout glued to the visible area when the on-screen keyboard opens.
  const vv = window.visualViewport;
  if (vv && isMobile) {
    const sync = () => {
      root.style.setProperty('--app-height', `${Math.round(vv.height)}px`);
      root.dataset.keyboard = String(window.innerHeight - vv.height > 120);
      if (vv.offsetTop) window.scrollTo(0, 0);
    };
    sync();
    vv.addEventListener('resize', sync);
    vv.addEventListener('scroll', sync);
  }
}
