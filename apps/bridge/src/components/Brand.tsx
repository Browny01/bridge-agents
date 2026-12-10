import { forwardRef, useId } from 'react';
import type { LucideProps } from 'lucide-react';
import type { AvatarFace, AvatarShape, BotCustomization } from '@bridge/core';

/**
 * The Bridge mark (the arch, its central pylon and the two cables) as a line icon, drawn on the
 * same 24-unit grid as lucide so it can sit in any icon slot. It uses `currentColor`, so it
 * follows the text colour in both themes. Stands for Bridge Native wherever the app shows a
 * connection or platform icon.
 */
export const BridgeGlyph = forwardRef<SVGSVGElement, LucideProps>(
  (
    {
      size = 24,
      color = 'currentColor',
      strokeWidth = 2,
      absoluteStrokeWidth,
      className = '',
      ...props
    },
    ref,
  ) => (
    <svg
      ref={ref}
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      strokeWidth={absoluteStrokeWidth ? (Number(strokeWidth) * 24) / Number(size) : strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={`bridge-glyph ${className}`.trim()}
      {...props}
    >
      <path d="M2 19C5 14.6 8.3 12.75 12 12.75S19 14.6 22 19" />
      <path d="M12 3.5v9.25" />
      <path d="M12 3.5c-.4 5.6-2.4 9.1-6.25 11.4M12 3.5c.4 5.6 2.4 9.1 6.25 11.4" />
    </svg>
  ),
);
BridgeGlyph.displayName = 'BridgeGlyph';

export function BridgeMark({ className = '' }: { className?: string }) {
  return (
    <img
      className={`bridge-mark ${className}`}
      src="/bridge-icon.png"
      width="32"
      height="32"
      alt=""
    />
  );
}

export const avatarColors = [
  '#8b57e8',
  '#5f64df',
  '#239ce5',
  '#29afaa',
  '#2ab66e',
  '#7fb135',
  '#e0a91f',
  '#e88727',
  '#e5533d',
  '#db4c93',
  '#b04ad8',
  '#6b7280',
];
const shapePaths: Record<AvatarShape, string> = {
  circle: 'M24 2C37 2 46 12 46 25S36 47 23 46 2 36 2 23 11 2 24 2Z',
  triangle: 'M20 5Q24-1 28 5L46 36Q50 44 40 45H8Q-1 44 3 36Z',
  rounded: 'M13 3H35Q45 3 45 14V34Q45 45 34 45H14Q3 45 3 34V14Q3 3 13 3Z',
  hexagon:
    'M19 3.5Q24 1 29 3.5L41 10Q45.5 12.5 45.5 17.5V30.5Q45.5 35.5 41 38L29 44.5Q24 47 19 44.5L7 38Q2.5 35.5 2.5 30.5V17.5Q2.5 12.5 7 10Z',
  diamond: 'M20 3.5Q24 0 28 3.5L44.5 20Q48 24 44.5 28L28 44.5Q24 48 20 44.5L3.5 28Q0 24 3.5 20Z',
  blob: 'M27 2.5C36 2 45 9 45.5 18C46 25 41.5 28 43.5 35C45.5 43 36 47.5 27.5 45.5C21 44 17 47.5 10 44.5C3 41.5 1.5 33 4 26C6 20 2.5 14 7.5 8.5C12.5 3 19 3 27 2.5Z',
};

/** Where the face sits (its vertical centre) for each shape. */
const faceY = (shape: AvatarShape) => (shape === 'triangle' ? 31 : 23);

function Face({ face, shape }: { face: AvatarFace; shape: AvatarShape }) {
  const y = faceY(shape);
  const stroke = {
    stroke: '#fff',
    strokeWidth: 3.5,
    strokeLinecap: 'round' as const,
    fill: 'none',
  };
  switch (face) {
    case 'happy':
      return <path {...stroke} d={`M16 ${y}q3-4.5 6 0M26 ${y}q3-4.5 6 0`} />;
    case 'calm':
      return (
        <path {...stroke} strokeWidth={3} d={`M16 ${y - 2}h6M26 ${y - 2}h6M20 ${y + 5}q4 3 8 0`} />
      );
    case 'wink':
      return <path {...stroke} d={`M19 ${y - 4}v5M26.5 ${y - 1}q3-3.5 6 0M20 ${y + 6}q4 3 8 0`} />;
    case 'visor':
      return <rect x={12} y={y - 5} width={24} height={8} rx={4} fill="#fff" opacity={0.92} />;
    case 'none':
      return null;
    default:
      // The original look: two tilted strokes.
      return shape === 'triangle' ? (
        <g {...stroke} transform={`rotate(-18 24 ${y})`}>
          <path d={`M19.5 ${y - 4}v5M28.5 ${y - 4}v5`} />
        </g>
      ) : (
        <g {...stroke} transform="rotate(-18 24 24)">
          <path d="M19 16v5M30 16v5" />
        </g>
      );
  }
}

const legacyColors = ['#8b57e8', '#239ce5', '#2ab66e', '#e88727', '#db4c93', '#5f64df', '#29afaa'];
const hashOf = (id: string) =>
  Array.from(id).reduce((sum, char) => (sum * 31 + char.charCodeAt(0)) >>> 0, 0);

/** The look an agent has before anyone customises it, derived from its id. */
export function defaultLook(id: string): { color: string; shape: AvatarShape } {
  const hash = hashOf(id);
  return {
    color: legacyColors[hash % legacyColors.length],
    shape: (['circle', 'triangle', 'rounded'] as const)[Math.floor(hash / 7) % 3],
  };
}

// Original geometric avatars; stable across devices without storing presentation data.
export function BotAvatar({
  id,
  small = false,
  appearance,
  className = '',
}: {
  id: string;
  small?: boolean;
  appearance?: Partial<BotCustomization>;
  className?: string;
}) {
  const key = useId().replace(/:/g, '');
  const fallback = defaultLook(id);
  const color = appearance?.color || fallback.color;
  const shape: AvatarShape =
    appearance?.shape && appearance.shape in shapePaths ? appearance.shape : fallback.shape;
  const path = shapePaths[shape];
  const glyph = appearance?.glyph?.trim();
  const fill = appearance?.color2 ? `url(#g${key})` : color;
  return (
    <svg
      className={`bot-avatar ${small ? 'small' : ''} ${className}`}
      viewBox="0 0 48 48"
      aria-hidden="true"
    >
      <defs>
        {appearance?.color2 && (
          <linearGradient id={`g${key}`} x1="0" y1="0" x2="1" y2="1">
            <stop offset="0" stopColor={color} />
            <stop offset="1" stopColor={appearance.color2} />
          </linearGradient>
        )}
        {appearance?.image && (
          <clipPath id={`c${key}`}>
            <path d={path} />
          </clipPath>
        )}
      </defs>
      {appearance?.image ? (
        <image
          href={appearance.image}
          width="48"
          height="48"
          preserveAspectRatio="xMidYMid slice"
          clipPath={`url(#c${key})`}
        />
      ) : (
        <>
          <path fill={fill} d={path} />
          {glyph ? (
            <text
              x="24"
              y={faceY(shape) + 1}
              textAnchor="middle"
              dominantBaseline="central"
              fill="#fff"
              fontSize={/\p{Extended_Pictographic}/u.test(glyph) ? 21 : glyph.length > 1 ? 17 : 21}
              fontWeight={650}
              fontFamily="var(--font-sans)"
            >
              {glyph}
            </text>
          ) : (
            <Face face={appearance?.face ?? 'dots'} shape={shape} />
          )}
        </>
      )}
    </svg>
  );
}
