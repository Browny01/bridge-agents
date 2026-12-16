import { Fragment, useEffect, useState, type ComponentType } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Search,
  Brain,
  Zap,
  Cpu,
  Server,
  PencilLine,
} from 'lucide-react';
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
  /** Options sharing a group sit under one heading; keep them adjacent. */
  group?: string;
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
            {filtered.map((o, i) => (
              <Fragment key={o.id}>
                {o.group && o.group !== filtered[i - 1]?.group && (
                  <Dropdown.Label className="picker-menu-label">{o.group}</Dropdown.Label>
                )}
                <Dropdown.Item
                  data-selected={value === o.id}
                  data-custom={o.id === CUSTOM || undefined}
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
              </Fragment>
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
  compact = false,
}: {
  model: string;
  provider: string;
  onChange: (model: string, provider: string) => void;
  reasoning?: string;
  serviceTier?: string;
  onOptionsChange?: (reasoning: string, serviceTier: string) => void;
  /** One grouped model list; provider, custom id, effort and speed sit under "Advanced". */
  compact?: boolean;
}) {
  const [advanced, setAdvanced] = useState(false);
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
  if (compact) {
    const key = (p: string, m: string) => `${p}\n${m}`;
    const current = key(provider, model);
    const options: PickerOption[] = [
      { id: key('', ''), name: 'Agent default' },
      ...connected.flatMap((p) =>
        (p.id === provider && model && !p.models.includes(model)
          ? [...p.models, model]
          : p.models
        ).map((m) => ({
          id: key(p.id, m),
          name: m.split('/').at(-1)!,
          detail: m,
          logo: p.id,
          group: p.name,
        })),
      ),
    ];
    // An agent saved with a provider that is now off keeps showing its model, unselectable.
    if (provider && model && !options.some((o) => o.id === current))
      options.push({
        id: current,
        name: model.split('/').at(-1)!,
        logo: provider,
        group: `${provider} (not connected)`,
        disabled: true,
      });
    const reasoningSteps = ['', 'low', 'medium', 'high'];
    if (reasoning && !reasoningSteps.includes(reasoning)) reasoningSteps.push(reasoning);
    const label = (v: string) =>
      v === 'xhigh' ? 'Extra high' : v ? `${v[0].toUpperCase()}${v.slice(1)}` : 'Default';
    const hasOptions = !!onOptionsChange && !!(cap?.reasoning || cap?.fast);
    return (
      <div className="model-inventory">
        <Picker
          label="Model"
          searchable
          searchPlaceholder="Search models…"
          value={current}
          options={options}
          onChange={(id) => {
            const [p, ...m] = id.split('\n');
            onChange(m.join('\n'), p);
            onOptionsChange?.('', '');
          }}
        />
        {!connected.length && !error && !!catalog && (
          <p className="field-hint">
            Connect or enable a provider in Settings → Providers to choose one here.
          </p>
        )}
        <button
          type="button"
          className="text-button advanced-toggle"
          aria-expanded={advanced}
          onClick={() => setAdvanced(!advanced)}
        >
          <ChevronRight size={14} data-open={advanced} />
          Advanced
        </button>
        {advanced && (
          <div className="model-advanced">
            <label className="model-custom">
              Custom model ID
              <input
                value={model}
                spellCheck={false}
                autoComplete="off"
                disabled={!provider && !connected.length}
                placeholder="Exactly as the provider names it"
                onChange={(e) => {
                  const id = e.target.value.trim();
                  onChange(id, id ? provider || connected[0]?.id || '' : '');
                }}
              />
            </label>
            {cap?.reasoning && onOptionsChange && (
              <div className="compute-field">
                <span className="picker-label">Reasoning effort</span>
                <div className="segmented" role="group" aria-label="Reasoning effort">
                  {reasoningSteps.map((v) => (
                    <button
                      key={v}
                      type="button"
                      aria-pressed={reasoning === v}
                      onClick={() => onOptionsChange(v, serviceTier)}
                    >
                      {label(v)}
                    </button>
                  ))}
                </div>
              </div>
            )}
            {cap?.fast && onOptionsChange && (
              <div className="compute-field">
                <span className="picker-label">Response speed</span>
                <div className="segmented" role="group" aria-label="Response speed">
                  {[
                    ['', 'Default'],
                    ['default', 'Standard'],
                    ['priority', 'Fast'],
                  ].map(([v, name]) => (
                    <button
                      key={v}
                      type="button"
                      aria-pressed={serviceTier === v}
                      onClick={() => onOptionsChange(reasoning, v)}
                    >
                      {name}
                    </button>
                  ))}
                </div>
                <small className="field-hint">Priority speed uses more credits.</small>
              </div>
            )}
            {!hasOptions && !!model && (
              <p className="field-hint">This model has no reasoning or speed options.</p>
            )}
          </div>
        )}
        {!catalog && !error && <p>Loading connected models…</p>}
        {error && <p role="alert">{error}</p>}
      </div>
    );
  }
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
