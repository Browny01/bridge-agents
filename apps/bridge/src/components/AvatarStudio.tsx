import { useRef, useState } from 'react';
import { ImagePlus, Shuffle, Trash2 } from 'lucide-react';
import { Button } from '@bridge/ui';
import { avatarFaces, avatarShapes, type BotCustomization } from '@bridge/core';
import { BotAvatar, avatarColors } from './Brand';
import { initials } from '../lib/agentTemplates';

type Look = Partial<BotCustomization>;

/** The same hue family, turned `degrees` around the color wheel, for two-tone avatars. */
export function shiftHue(hex: string, degrees: number) {
  const n = parseInt(hex.slice(1), 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => v / 255);
  const max = Math.max(r, g, b),
    min = Math.min(r, g, b),
    l = (max + min) / 2,
    d = max - min;
  const s = d ? d / (1 - Math.abs(2 * l - 1)) : 0;
  let h = !d ? 0 : max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  h = (h * 60 + degrees + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s,
    x = c * (1 - Math.abs(((h / 60) % 2) - 1)),
    m = l - c / 2;
  const [r2, g2, b2] =
    h < 60
      ? [c, x, 0]
      : h < 120
        ? [x, c, 0]
        : h < 180
          ? [0, c, x]
          : h < 240
            ? [0, x, c]
            : h < 300
              ? [x, 0, c]
              : [c, 0, x];
  return `#${[r2, g2, b2]
    .map((v) =>
      Math.round((v + m) * 255)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
}

/** A square picture for an avatar: centre-cropped to 160 px, as a small data URL. */
export async function avatarImage(file: File) {
  if (!file.type.startsWith('image/')) throw new Error('Choose an image file.');
  const bitmap = await createImageBitmap(file);
  const side = Math.min(bitmap.width, bitmap.height);
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 160;
  canvas
    .getContext('2d')!
    .drawImage(
      bitmap,
      (bitmap.width - side) / 2,
      (bitmap.height - side) / 2,
      side,
      side,
      0,
      0,
      160,
      160,
    );
  bitmap.close();
  const webp = canvas.toDataURL('image/webp', 0.85);
  return webp.startsWith('data:image/webp') ? webp : canvas.toDataURL('image/jpeg', 0.85);
}

export function randomLook(): Look {
  const pick = <T,>(items: readonly T[]) => items[Math.floor(Math.random() * items.length)];
  const color = pick(avatarColors.slice(0, -1));
  return {
    color,
    shape: pick(avatarShapes),
    face: pick(avatarFaces.filter((f) => f !== 'none')),
    color2: Math.random() < 0.4 ? shiftHue(color, 40) : '',
    glyph: '',
    image: '',
  };
}

const faceNames: Record<string, string> = {
  dots: 'Classic',
  happy: 'Happy',
  calm: 'Calm',
  wink: 'Wink',
  visor: 'Visor',
  none: 'Plain',
};

/** Pick an agent's look: shape, face or letters, colors, or a photo. */
export function AvatarStudio({
  id,
  name,
  look,
  onChange,
  allowPhoto,
}: {
  id: string;
  name: string;
  look: Look;
  onChange: (patch: Look) => void;
  allowPhoto: boolean;
}) {
  const file = useRef<HTMLInputElement>(null);
  const [error, setError] = useState('');
  const lettering = look.glyph !== undefined && look.glyph !== '';
  const base = { ...look, image: '' };
  return (
    <div className="avatar-studio">
      <div className="studio-stage">
        <BotAvatar id={id} appearance={look} className="studio-preview" />
        <div className="studio-stage-actions">
          <Button onClick={() => onChange(randomLook())}>
            <Shuffle size={15} />
            Shuffle
          </Button>
          {allowPhoto && (
            <>
              <Button onClick={() => file.current?.click()}>
                <ImagePlus size={15} />
                {look.image ? 'Change photo' : 'Use a photo'}
              </Button>
              {look.image && (
                <Button variant="ghost" onClick={() => onChange({ image: '' })}>
                  <Trash2 size={15} />
                  Remove photo
                </Button>
              )}
              <input
                ref={file}
                type="file"
                accept="image/*"
                hidden
                onChange={(e) => {
                  const picked = e.target.files?.[0];
                  e.target.value = '';
                  if (!picked) return;
                  setError('');
                  avatarImage(picked)
                    .then((image) => onChange({ image }))
                    .catch((err) => setError(String(err)));
                }}
              />
            </>
          )}
        </div>
      </div>
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      <fieldset className="studio-row" disabled={!!look.image}>
        <legend>Shape</legend>
        <div className="studio-options">
          {avatarShapes.map((shape) => (
            <button
              key={shape}
              type="button"
              className="studio-option"
              aria-label={`${shape[0].toUpperCase()}${shape.slice(1)} shape`}
              aria-pressed={(look.shape ?? 'circle') === shape}
              onClick={() => onChange({ shape })}
            >
              <BotAvatar id={id} appearance={{ ...base, shape, face: 'none', glyph: '' }} small />
            </button>
          ))}
        </div>
      </fieldset>
      <fieldset className="studio-row" disabled={!!look.image}>
        <legend>Face</legend>
        <div className="studio-options">
          {avatarFaces.map((face) => (
            <button
              key={face}
              type="button"
              className="studio-option"
              aria-label={`${faceNames[face]} face`}
              title={faceNames[face]}
              aria-pressed={!lettering && (look.face ?? 'dots') === face}
              onClick={() => onChange({ face, glyph: '' })}
            >
              <BotAvatar id={id} appearance={{ ...base, face, glyph: '' }} small />
            </button>
          ))}
          <button
            type="button"
            className="studio-option"
            aria-label="Letters or emoji"
            title="Letters or emoji"
            aria-pressed={lettering}
            onClick={() => onChange({ glyph: lettering ? '' : initials(name) || 'A' })}
          >
            <BotAvatar id={id} appearance={{ ...base, glyph: initials(name) || 'Aa' }} small />
          </button>
        </div>
        {lettering && (
          <label className="studio-glyph">
            Letters or emoji
            <input
              value={look.glyph}
              maxLength={4}
              onChange={(e) => onChange({ glyph: e.target.value })}
              placeholder="AB or 🦊"
            />
          </label>
        )}
      </fieldset>
      <fieldset className="studio-row" disabled={!!look.image}>
        <legend>Color</legend>
        <div className="studio-swatches">
          {avatarColors.map((color) => (
            <button
              key={color}
              type="button"
              className="studio-swatch"
              aria-label={`Color ${color}`}
              aria-pressed={look.color === color}
              style={{ background: color }}
              onClick={() => onChange({ color, color2: look.color2 ? shiftHue(color, 40) : '' })}
            />
          ))}
          <label className="studio-swatch custom" title="Custom color">
            <span className="sr-only">Custom color</span>
            <input
              type="color"
              aria-label="Custom color"
              value={look.color || '#8b57e8'}
              onChange={(e) =>
                onChange({
                  color: e.target.value,
                  color2: look.color2 ? shiftHue(e.target.value, 40) : '',
                })
              }
            />
          </label>
        </div>
        <div className="segmented studio-fill" role="group" aria-label="Fill">
          <button
            type="button"
            aria-pressed={!look.color2}
            onClick={() => onChange({ color2: '' })}
          >
            Solid
          </button>
          <button
            type="button"
            aria-pressed={!!look.color2}
            onClick={() => onChange({ color2: shiftHue(look.color || '#8b57e8', 40) })}
          >
            Gradient
          </button>
          {look.color2 && (
            <label className="studio-second" title="Second color">
              <input
                type="color"
                aria-label="Second color"
                value={look.color2}
                onChange={(e) => onChange({ color2: e.target.value })}
              />
            </label>
          )}
        </div>
      </fieldset>
    </div>
  );
}
