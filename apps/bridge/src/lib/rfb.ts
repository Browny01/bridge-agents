import { nativeAvailable } from './native';

// noVNC probes H.264 by decoding a frame during module evaluation. WebKitGTK's
// NVIDIA decoder can abort the web process; use the normal RFB image encodings.
export async function withoutVideoDecoder<T>(target: object, load: () => Promise<T>): Promise<T> {
  const descriptor = Object.getOwnPropertyDescriptor(target, 'VideoDecoder');
  if (descriptor && !descriptor.configurable)
    throw new Error('This webview cannot safely initialize the screen decoder.');
  Reflect.deleteProperty(target, 'VideoDecoder');
  try {
    return await load();
  } finally {
    if (descriptor) Object.defineProperty(target, 'VideoDecoder', descriptor);
  }
}
export function loadRfb() {
  const load = () => import('@novnc/novnc');
  return nativeAvailable &&
    /Linux/.test(navigator.userAgent) &&
    /AppleWebKit/.test(navigator.userAgent)
    ? withoutVideoDecoder(window, load)
    : load();
}
