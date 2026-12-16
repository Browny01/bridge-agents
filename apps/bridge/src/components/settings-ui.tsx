import { useId, type ReactNode } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { Check, MoreHorizontal } from 'lucide-react';
import { Button } from '@bridge/ui';

/** A titled group of rows rendered as one rounded card. */
export function Group({
  title,
  description,
  children,
}: {
  title?: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <section className="s-group">
      {(title || description) && (
        <header>
          {title && <h3>{title}</h3>}
          {description && <p>{description}</p>}
        </header>
      )}
      <div className="s-card">{children}</div>
    </section>
  );
}

export function Row({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="s-row">
      <div className="s-row-copy">
        <span>{title}</span>
        {hint && <small>{hint}</small>}
      </div>
      <div className="s-row-control">{children}</div>
    </div>
  );
}

/** The "…" button at the end of a row: secondary actions live here, the primary one stays visible. */
export function RowMenu({
  label,
  items,
}: {
  label: string;
  items: { label: string; onSelect: () => void; disabled?: boolean; danger?: boolean }[];
}) {
  return (
    <Dropdown.Root>
      <Dropdown.Trigger asChild>
        <Button variant="ghost" className="icon-button" aria-label={label} title={label}>
          <MoreHorizontal size={16} aria-hidden="true" />
        </Button>
      </Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content className="dropdown-content" align="end" sideOffset={6}>
          {items.map((item) => (
            <Dropdown.Item
              key={item.label}
              disabled={item.disabled}
              data-danger={item.danger || undefined}
              onSelect={item.onSelect}
            >
              <span className="menu-text">{item.label}</span>
            </Dropdown.Item>
          ))}
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  );
}

export function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  const id = useId();
  return (
    <label className="s-row s-toggle">
      <span className="s-row-copy">
        <span id={`${id}-l`}>{label}</span>
        {hint && <small id={`${id}-d`}>{hint}</small>}
      </span>
      <input
        type="checkbox"
        className="switch"
        aria-labelledby={`${id}-l`}
        aria-describedby={hint ? `${id}-d` : undefined}
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
      />
    </label>
  );
}

export function Slider({
  label,
  hint,
  value,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (value: number) => void;
}) {
  const fill = ((value - min) / (max - min)) * 100;
  return (
    <div className="s-row s-slider">
      <div className="s-row-copy">
        <span>{label}</span>
        {hint && <small>{hint}</small>}
      </div>
      <div className="s-slider-control">
        <input
          aria-label={label}
          type="range"
          min={min}
          max={max}
          step={step}
          value={value}
          style={{ ['--fill' as string]: `${fill}%` }}
          onChange={(e) => onChange(Number(e.target.value))}
        />
        <output>{Math.round(value * 100)}%</output>
      </div>
    </div>
  );
}

export function Segmented<T extends string>({
  label,
  hint,
  value,
  options,
  onChange,
}: {
  label: string;
  hint?: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <Row title={label} hint={hint}>
      <div className="segmented" role="group" aria-label={label}>
        {options.map((o) => (
          <button
            key={o.value}
            type="button"
            aria-pressed={value === o.value}
            onClick={() => onChange(o.value)}
          >
            {o.label}
          </button>
        ))}
      </div>
    </Row>
  );
}

export function Swatch({
  label,
  color,
  active,
  onClick,
}: {
  label: string;
  color: string;
  active: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="swatch"
      aria-label={label}
      aria-pressed={active}
      title={label}
      style={{ ['--swatch' as string]: color }}
      onClick={onClick}
    >
      {active && <Check size={15} strokeWidth={3} />}
    </button>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd>{children}</kbd>;
}
