import { useEffect, useState, type ComponentType } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { Check, ChevronDown, Search, Brain, Zap, Cpu, Server, PencilLine } from 'lucide-react';
import type { ModelCatalog } from '@bridge/core';
import { useBridge } from '../lib/store';
import { ProviderLogo } from './ProviderLogo';

export type PickerOption = {
  id: string;
  name: string;
  /** A second line under the name (shown when it differs from the name). */
  detail?: string;
  /** Model provider id whose logo leads the option. */
  logo?: string;
  disabled?: boolean;
};

/** The id of the "Custom…" entry model lists end with. */
export const CUSTOM = '\u0000custom';

/**
 * Bridge's standard dropdown for providers, models and model options: a labelled trigger, an
 * optional search box, provider logos and a check on the current choice.
 */
export function Picker({
  label,
  value,
  options,
  onChange,
  searchable = false,
  icon: Icon = Cpu,
  placeholder = 'Agent default',
  searchPlaceholder = 'Search…',
}: {
  label: string;
  value: string;
  options: PickerOption[];
  onChange: (id: string) => void;
  searchable?: boolean;
  icon?: ComponentType<{ size?: number }>;
  placeholder?: string;
  searchPlaceholder?: string;
}) {
  const selectedOption = options.find((o) => o.id === value);
  const [query, setQuery] = useState('');
  const filtered = options.filter(
    (o) => o.id === CUSTOM || `${o.name} ${o.id}`.toLowerCase().includes(query.toLowerCase()),
  );
  return (
    <label className="picker-field">
      <span className="picker-label">
        <Icon size={15} />
        {label}
      </span>
      <Dropdown.Root onOpenChange={() => setQuery('')}>
        <Dropdown.Trigger asChild>
          <button type="button" role="combobox" aria-label={label} className="picker-trigger">
            {selectedOption?.logo !== undefined && (
              <ProviderLogo id={selectedOption.logo} size="sm" />
            )}
            <span>{selectedOption?.name || value || placeholder}</span>
            <ChevronDown size={17} />
          </button>
        </Dropdown.Trigger>
        <Dropdown.Portal>
          <Dropdown.Content className="dropdown-content model-menu" sideOffset={6} align="start">
            {searchable && (
              <div className="picker-search">
                <Search size={16} />
                <input
                  aria-label={`Search ${label.toLowerCase()}`}
                  placeholder={searchPlaceholder}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => e.stopPropagation()}
                />
              </div>
            )}
            <Dropdown.Label className="picker-menu-label">{label}</Dropdown.Label>
            {!filtered.some((o) => o.id !== CUSTOM) && (
              <p className="picker-empty">No matches. Try another name.</p>
            )}
            {filtered.map((o) => (
              <Dropdown.Item
                data-selected={value === o.id}
                data-custom={o.id === CUSTOM || undefined}
                key={o.id}
                disabled={o.disabled}
                onSelect={() => onChange(o.id)}
              >
                {o.logo !== undefined && <ProviderLogo id={o.logo} size="sm" />}
                {o.id === CUSTOM && <PencilLine size={15} />}
                <span>
                  <strong>{o.name}</strong>
                  {o.detail && o.detail !== o.name && <small>{o.detail}</small>}
                </span>
                {value === o.id && <Check size={15} />}
              </Dropdown.Item>
            ))}
          </Dropdown.Content>
        </Dropdown.Portal>
      </Dropdown.Root>
    </label>
  );
}

/**
 * A model dropdown for one provider's models, ending with "Custom…" for an id the provider did
 * not list. Choosing it shows a text field; no other path types a model id.
 */
export function ModelChoice({
  label = 'Available model',
  value,
  models,
  onChange,
  placeholder = 'Agent default',
  allowDefault = false,
}: {
  label?: string;
  value: string;
  models: string[];
  onChange: (model: string) => void;
  placeholder?: string;
  allowDefault?: boolean;
}) {
  const listed = !value || models.includes(value);
  const [custom, setCustom] = useState(!listed);
  useEffect(() => {
    if (value && !models.includes(value)) setCustom(true);
  }, [value, models]);
  return (
    <div className="model-choice">
      <Picker
        label={label}
        searchable
        searchPlaceholder="Search models…"
        placeholder={placeholder}
        value={custom ? CUSTOM : value}
        options={[
          ...(allowDefault ? [{ id: '', name: 'Agent default' }] : []),
          ...models.map((id) => ({ id, name: id.split('/').at(-1)!, detail: id })),
          { id: CUSTOM, name: custom && value ? `Custom: ${value}` : 'Custom…' },
        ]}
        onChange={(id) => {
          if (id === CUSTOM) {
            setCustom(true);
            return;
          }
          setCustom(false);
          onChange(id);
        }}
      />
      {custom && (
        <label className="model-custom">
          Custom model ID
          <input
            value={value}
            spellCheck={false}
            autoComplete="off"
            placeholder="Exactly as the provider names it"
            onChange={(e) => onChange(e.target.value.trim())}
          />
        </label>
      )}
    </div>
  );
}

const efforts = ['', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'];

export function ModelPicker({
  model,
  provider,
  onChange,
  reasoning = '',
  serviceTier = '',
  onOptionsChange,
}: {
  model: string;
  provider: string;
  onChange: (model: string, provider: string) => void;
  reasoning?: string;
  serviceTier?: string;
  onOptionsChange?: (reasoning: string, serviceTier: string) => void;
}) {
  const backend = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile);
  const [catalog, setCatalog] = useState<ModelCatalog>(),
    [error, setError] = useState('');
  useEffect(() => {
    let current = true;
    setCatalog(undefined);
    setError('');
    if (!backend?.models) {
      setError('Model selection is unavailable on this connection.');
      return;
    }
    void backend
      .models(profile)
      .then((r) => {
        if (current) setCatalog(r);
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [backend, profile]);
  const connected = catalog?.providers.filter((p) => p.connected) ?? [],
    selected = connected.find((p) => p.id === provider),
    cap = selected?.capabilities?.[model];
  return (
    <div className="model-inventory">
      {backend &&
        'providerManagement' in backend &&
        !!backend.providerManagement &&
        (provider || model) && (
          <button
            type="button"
            className="button button-secondary"
            onClick={() => onChange('', '')}
          >
            Use default
          </button>
        )}
      <Picker
        label="Connected provider"
        icon={Server}
        searchable
        searchPlaceholder="Search providers…"
        value={provider}
        options={[
          { id: '', name: 'Agent default' },
          ...connected.map((p) => ({ id: p.id, name: p.name, detail: p.id, logo: p.id })),
          // An agent saved with a provider that is now off keeps showing it, unselectable.
          ...(provider && catalog && !selected
            ? [
                {
                  id: provider,
                  name: `${provider} (not connected)`,
                  logo: provider,
                  disabled: true,
                },
              ]
            : []),
        ]}
        onChange={(p) => {
          onChange(p ? (catalog?.providers.find((x) => x.id === p)?.models[0] ?? '') : '', p);
          onOptionsChange?.('', '');
        }}
      />
      {provider && (
        <ModelChoice
          value={model}
          models={selected?.models ?? []}
          onChange={(m) => {
            onChange(m, provider);
            onOptionsChange?.('', '');
          }}
        />
      )}
      {cap?.reasoning && onOptionsChange && (
        <Picker
          label="Reasoning effort"
          icon={Brain}
          value={reasoning}
          options={efforts.map((id) => ({
            id,
            name:
              id === 'xhigh'
                ? 'Extra high'
                : id === 'max'
                  ? 'Maximum'
                  : id
                    ? `${id[0].toUpperCase()}${id.slice(1)}`
                    : 'Agent default',
          }))}
          onChange={(r) => onOptionsChange(r, serviceTier)}
        />
      )}{' '}
      {cap?.fast && onOptionsChange && (
        <Picker
          label="Response speed"
          icon={Zap}
          value={serviceTier}
          options={[
            { id: '', name: 'Agent default' },
            { id: 'default', name: 'Standard' },
            { id: 'priority', name: 'Fast (priority)' },
          ]}
          onChange={(tier) => onOptionsChange(reasoning, tier)}
        />
      )}
      <p className="field-hint">
        {connected.length > 0
          ? 'Lists every enabled and connected provider. Reasoning and speed depend on the model; priority may cost more.'
          : 'Connect or enable a provider in Settings → Providers to choose one here.'}
      </p>
      {!catalog && !error && <p>Loading connected models…</p>}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}
