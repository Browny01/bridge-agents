import { Cpu } from 'lucide-react';
import { logoUrl, platformLogos, providerMark, type LogoMark } from './platformLogos';
import { BridgeNativeIcon } from './Brand';
import './provider-logo.css';

/** One official mark: one-colour marks are a mask in the text (or brand) colour. */
export function Mark({ mark }: { mark: LogoMark }) {
  const url = logoUrl(mark.file);
  const scale = mark.scale ? { scale: String(mark.scale) } : {};
  if (mark.mode !== 'mono')
    return <img className="platform-mark" src={url} alt="" draggable={false} style={scale} />;
  const mask = `url("${url}")`;
  return (
    <span
      className="platform-mark"
      style={{ WebkitMaskImage: mask, maskImage: mask, backgroundColor: mark.color, ...scale }}
    />
  );
}

/** A model provider's logo on a small neutral tile, or a neutral chip icon. */
export function ProviderLogo({ id, size = 'md' }: { id: string; size?: 'sm' | 'md' | 'lg' }) {
  const mark = providerMark(id);
  // Hermes providers that predate the platform marks keep their bundled raster icons.
  const legacy = !mark && /google|gemini|nous/i.exec(id)?.[0].toLowerCase();
  if (legacy)
    return (
      <span className="provider-logo-tile" data-size={size} data-logo={id} aria-hidden="true">
        <img src={`/providers/${legacy === 'gemini' ? 'google' : legacy}.png`} alt="" />
      </span>
    );
  return (
    <span
      className="provider-logo-tile platform-logo"
      data-size={size}
      data-logo={mark ? id : 'fallback'}
      data-marks="1"
      aria-hidden="true"
    >
      {mark ? <Mark mark={mark} /> : <Cpu size={size === 'sm' ? 12 : 15} strokeWidth={1.6} />}
    </span>
  );
}

/** A small platform logo for a sidebar row; the platform name is its tooltip and accessible name. */
export function PlatformMark({ platform, label }: { platform?: string; label?: string }) {
  const mark = platformLogos[platform ?? '']?.[0];
  if (!mark && platform !== 'bridge-native') return null;
  return (
    <span className="bot-platform" role="img" aria-label={label} title={label}>
      {mark ? <Mark mark={mark} /> : <BridgeNativeIcon />}
    </span>
  );
}
