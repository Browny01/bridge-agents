import { useState, type ReactNode } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Maximize2, Pencil, X } from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';

/** A titled block in the agent editor. */
export function AgentSection({
  title,
  hint,
  action,
  tone,
  children,
}: {
  title: string;
  hint?: string;
  action?: ReactNode;
  tone?: 'danger';
  children: ReactNode;
}) {
  return (
    <section className={`agent-section ${tone ?? ''}`} aria-label={title}>
      <header>
        <div>
          <h3>{title}</h3>
          {hint && <p>{hint}</p>}
        </div>
        {action}
      </header>
      {children}
    </section>
  );
}

/** The agent's instructions, with a roomy editor for long ones. */
export function InstructionsField({
  value,
  onChange,
  name,
  rows = 9,
  preview = false,
}: {
  value: string;
  onChange: (value: string) => void;
  name: string;
  rows?: number;
  /** Show a clipped read-only preview and an Edit button instead of an inline textarea. */
  preview?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const words = value.trim() ? value.trim().split(/\s+/).length : 0;
  return (
    <>
      <div className="instructions-field">
        {preview ? (
          <button
            type="button"
            className="instructions-preview"
            data-long={value.length > 240 || value.split('\n').length > 4 || undefined}
            aria-label="Edit instructions"
            onClick={() => setOpen(true)}
          >
            {value.trim() || `How should ${name || 'this agent'} work? Not set yet.`}
          </button>
        ) : (
          <textarea
            aria-label="Instructions"
            value={value}
            rows={rows}
            onChange={(e) => onChange(e.target.value)}
            placeholder={`How should ${name || 'this agent'} work? What should it always know or never do?`}
          />
        )}
        <div className="instructions-meta">
          <small>{words ? `${words.toLocaleString()} words` : 'No instructions yet'}</small>
          <button type="button" className="text-button" onClick={() => setOpen(true)}>
            {preview ? <Pencil size={13} /> : <Maximize2 size={13} />}
            {preview ? 'Edit' : 'Open editor'}
          </button>
        </div>
      </div>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="instructions-dialog">
            <div className="dialog-heading">
              <Dialog.Title>{name ? `${name}’s instructions` : 'Instructions'}</Dialog.Title>
              <Dialog.Close asChild>
                <IconButton label="Close instructions editor">
                  <X size={18} />
                </IconButton>
              </Dialog.Close>
            </div>
            <Dialog.Description className="field-hint">
              Applies to new conversations. Plain sentences and short lists work best.
            </Dialog.Description>
            <textarea
              aria-label="Instructions (full editor)"
              autoFocus
              value={value}
              onChange={(e) => onChange(e.target.value)}
            />
            <div className="dialog-actions">
              <small>{words.toLocaleString()} words</small>
              <Dialog.Close asChild>
                <Button variant="primary">Done</Button>
              </Dialog.Close>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}

const dials = [
  { value: 'cheap', label: 'Thrifty', hint: 'Low effort; steps up only when stuck.' },
  { value: 'balanced', label: 'Balanced', hint: 'Steps up when something fails.' },
  { value: 'best', label: 'Best', hint: 'Strongest model and effort on every step.' },
];

/** Bridge Native's compute dial. */
export function ComputeField({
  value,
  onChange,
}: {
  value?: string;
  onChange: (value: string) => void;
}) {
  const current = dials.find((d) => d.value === (value || 'balanced')) ?? dials[1];
  return (
    <div className="compute-field">
      <span className="picker-label">Compute</span>
      <div className="segmented" role="group" aria-label="Compute">
        {dials.map((d) => (
          <button
            key={d.value}
            type="button"
            aria-pressed={current.value === d.value}
            onClick={() => onChange(d.value)}
          >
            {d.label}
          </button>
        ))}
      </div>
      <small className="field-hint">{current.hint}</small>
    </div>
  );
}
