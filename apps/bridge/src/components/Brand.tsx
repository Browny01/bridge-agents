import type { BotCustomization } from '@bridge/core';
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

// Original geometric avatars; stable across devices without storing presentation data.
export function BotAvatar({
  id,
  small = false,
  appearance,
}: {
  id: string;
  small?: boolean;
  appearance?: Partial<BotCustomization>;
}) {
  const hash = Array.from(id).reduce((sum, char) => (sum * 31 + char.charCodeAt(0)) >>> 0, 0);
  const colors = ['#8b57e8', '#239ce5', '#2ab66e', '#e88727', '#db4c93', '#5f64df', '#29afaa'];
  return (
    <svg className={`bot-avatar ${small ? 'small' : ''}`} viewBox="0 0 48 48" aria-hidden="true">
      <path
        fill={appearance?.color || colors[hash % colors.length]}
        d={
          [
            'M24 2C37 2 46 12 46 25S36 47 23 46 2 36 2 23 11 2 24 2Z',
            'M20 5Q24-1 28 5L46 36Q50 44 40 45H8Q-1 44 3 36Z',
            'M13 3H35Q45 3 45 14V34Q45 45 34 45H14Q3 45 3 34V14Q3 3 13 3Z',
          ][
            appearance?.shape
              ? ['circle', 'triangle', 'rounded'].indexOf(appearance.shape)
              : Math.floor(hash / 7) % 3
          ]
        }
      />
      <g stroke="#fff" strokeWidth="3.5" strokeLinecap="round" transform="rotate(-18 24 24)">
        <path d="M19 16v5M30 16v5" />
      </g>
    </svg>
  );
}
