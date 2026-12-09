import {
  forwardRef,
  useId,
  useRef,
  type ButtonHTMLAttributes,
  type HTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
} from 'react';
import { cn } from './button';

/*
 * Presentational primitives for the Bridge design system. They hold no app state and
 * render plain, accessible HTML styled by `@bridge/ui/styles.css`. See docs/design-system.md.
 */

/** A rounded surface with a hairline border. `inset` removes padding for row lists. */
export function Card({
  inset = false,
  className,
  ...props
}: HTMLAttributes<HTMLDivElement> & { inset?: boolean }) {
  return <div className={cn('ui-card', inset && 'ui-card-inset', className)} {...props} />;
}

/** A muted group label above a card of rows ("Permissions", "Others" in the settings reference). */
export function Section({
  title,
  description,
  className,
  children,
  ...props
}: HTMLAttributes<HTMLElement> & { title?: ReactNode; description?: ReactNode }) {
  return (
    <section className={cn('ui-section', className)} {...props}>
      {(title || description) && (
        <header className="ui-section-header">
          {title && <h3>{title}</h3>}
          {description && <p>{description}</p>}
        </header>
      )}
      {children}
    </section>
  );
}

/** Title + muted description on the left, an optional control on the right. */
export function Row({
  title,
  description,
  control,
  className,
  ...props
}: Omit<HTMLAttributes<HTMLDivElement>, 'title'> & {
  title: ReactNode;
  description?: ReactNode;
  control?: ReactNode;
}) {
  return (
    <div className={cn('ui-row', className)} {...props}>
      <div className="ui-row-copy">
        <span className="ui-row-title">{title}</span>
        {description && <small className="ui-row-description">{description}</small>}
      </div>
      {control !== undefined && <div className="ui-row-control">{control}</div>}
    </div>
  );
}

/** A navigation or list button: leading icon, label, optional trailing element. */
export const ListItem = forwardRef<
  HTMLButtonElement,
  ButtonHTMLAttributes<HTMLButtonElement> & {
    icon?: ReactNode;
    trailing?: ReactNode;
    selected?: boolean;
  }
>(({ icon, trailing, selected, className, children, type = 'button', ...props }, ref) => (
  <button
    ref={ref}
    type={type}
    className={cn('ui-list-item', selected && 'selected', className)}
    data-selected={selected || undefined}
    {...props}
  >
    {icon}
    <span className="ui-list-item-label">{children}</span>
    {trailing && <span className="ui-list-item-trailing">{trailing}</span>}
  </button>
));
ListItem.displayName = 'ListItem';

type Tone = 'neutral' | 'accent' | 'success' | 'warning' | 'danger';

/** A small status label ("Native", "Soon", "Supported"). */
export function Badge({
  tone = 'neutral',
  className,
  ...props
}: HTMLAttributes<HTMLSpanElement> & { tone?: Tone }) {
  return <span className={cn('ui-badge', `ui-tone-${tone}`, className)} {...props} />;
}

/**
 * A rounded pill for tags such as skills ("owner/ name"). Pass `onClick` to make it a button;
 * `ghost` renders the dashed "+ Add" style.
 */
export function Chip({
  prefix,
  ghost,
  className,
  children,
  onClick,
  ...props
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'prefix'> & {
  prefix?: ReactNode;
  ghost?: boolean;
}) {
  const content = (
    <>
      {prefix && <span className="ui-chip-prefix">{prefix}</span>}
      {children}
    </>
  );
  const classes = cn('ui-chip', ghost && 'ui-chip-ghost', className);
  return onClick ? (
    <button type="button" className={classes} onClick={onClick} {...props}>
      {content}
    </button>
  ) : (
    <span className={classes}>{content}</span>
  );
}

/** A hairline rule; with a label it becomes a centred divider ("new messages", dates). */
export function Divider({
  label,
  tone = 'neutral',
  className,
  ...props
}: HTMLAttributes<HTMLDivElement> & { label?: ReactNode; tone?: 'neutral' | 'accent' }) {
  return label ? (
    <div
      role="separator"
      className={cn('ui-divider', 'ui-divider-labelled', `ui-tone-${tone}`, className)}
      {...props}
    >
      <span>{label}</span>
    </div>
  ) : (
    <hr className={cn('ui-divider', className)} {...(props as HTMLAttributes<HTMLHRElement>)} />
  );
}

/** Round avatar from an image, emoji or initials. */
export function Avatar({
  src,
  name,
  emoji,
  size = 'md',
  className,
}: {
  src?: string;
  name: string;
  emoji?: string;
  size?: 'sm' | 'md' | 'lg';
  className?: string;
}) {
  const initials = name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase())
    .join('');
  return (
    <span className={cn('ui-avatar', `ui-avatar-${size}`, className)} aria-hidden="true">
      {src ? <img src={src} alt="" /> : (emoji ?? initials)}
    </span>
  );
}

/** A thin determinate bar, e.g. plan usage. `value` is 0..1. */
export function ProgressBar({
  value,
  label,
  className,
}: {
  value: number;
  label: string;
  className?: string;
}) {
  return (
    <progress
      className={cn('ui-progress', className)}
      aria-label={label}
      max={1}
      value={Math.max(0, Math.min(1, value))}
    />
  );
}

function SearchGlyph() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <circle cx="11" cy="11" r="7" />
      <path d="m20 20-3.5-3.5" />
    </svg>
  );
}
function ClearGlyph() {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <path d="M18 6 6 18M6 6l12 12" />
    </svg>
  );
}

/** Rounded search input with a leading glyph and a clear button once it has text. */
export function SearchField({
  value,
  onValueChange,
  label,
  className,
  onKeyDown,
  ...props
}: Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange'> & {
  value: string;
  onValueChange: (value: string) => void;
  /** Accessible name of the input. */
  label: string;
}) {
  const input = useRef<HTMLInputElement>(null);
  /** Clearing never strands focus on <body>: the clear button unmounts, so focus the field. */
  const clear = () => {
    onValueChange('');
    input.current?.focus();
  };
  return (
    <div className={cn('ui-search', className)}>
      <SearchGlyph />
      <input
        ref={input}
        type="search"
        aria-label={label}
        value={value}
        onChange={(e) => onValueChange(e.target.value)}
        {...props}
        onKeyDown={(e) => {
          if (e.key === 'Escape' && value) {
            e.preventDefault();
            clear();
            return;
          }
          onKeyDown?.(e);
        }}
      />
      {value && (
        <button
          type="button"
          className="ui-search-clear"
          aria-label={`Clear ${label.toLowerCase()}`}
          onClick={clear}
        >
          <ClearGlyph />
        </button>
      )}
    </div>
  );
}

/**
 * Segmented pill tabs ("Overview / Calendar / Skills"). Renders an ARIA tablist; the caller owns
 * the panels and passes their ids so `aria-controls` stays correct.
 */
export function SegmentedTabs<T extends string>({
  items,
  value,
  onChange,
  label,
  tabId = (id) => `tab-${id}`,
  panelId,
  className,
}: {
  items: readonly { id: T; label: ReactNode }[];
  value: T;
  onChange: (id: T) => void;
  label: string;
  tabId?: (id: T) => string;
  panelId?: (id: T) => string;
  className?: string;
}) {
  const fallback = useId();
  return (
    <div className={cn('ui-segmented', className)} role="tablist" aria-label={label}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="tab"
          id={tabId(item.id) || `${fallback}-${item.id}`}
          aria-selected={value === item.id}
          aria-controls={panelId?.(item.id)}
          tabIndex={value === item.id ? 0 : -1}
          onClick={() => onChange(item.id)}
          onKeyDown={(e) => {
            if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
            e.preventDefault();
            const i = items.findIndex((t) => t.id === value);
            const next =
              items[(i + (e.key === 'ArrowRight' ? 1 : items.length - 1)) % items.length];
            onChange(next.id);
            (
              e.currentTarget.parentElement?.querySelector(
                `[id="${tabId(next.id)}"]`,
              ) as HTMLElement | null
            )?.focus();
          }}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="ui-kbd">{children}</kbd>;
}
