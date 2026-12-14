import { useEffect, useState } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { Check, ChevronDown, Search, Brain, Zap, Cpu, Server } from 'lucide-react';
import type { ModelCatalog } from '@bridge/core';
import { useBridge } from '../lib/store';
function Picker({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: { id: string; name: string; icon?: string }[];
  onChange: (id: string) => void;
}) {
  const selectedOption = options.find((o) => o.id === value);
  const Icon =
    label === 'Reasoning effort'
      ? Brain
      : label === 'Response speed'
        ? Zap
        : label === 'Connected provider'
          ? Server
          : Cpu;
  const searchable = ['Available model', 'Connected provider'].includes(label);
  const [query, setQuery] = useState('');
  const filtered = options.filter((o) =>
    `${o.name} ${o.id}`.toLowerCase().includes(query.toLowerCase()),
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
            {selectedOption?.icon && (
              <img className="provider-logo" src={selectedOption.icon} alt="" />
            )}
            <span>{selectedOption?.name || value || 'Agent default'}</span>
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
                  placeholder={label === 'Available model' ? 'Search models…' : 'Search providers…'}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => e.stopPropagation()}
                />
              </div>
            )}
            <Dropdown.Label className="picker-menu-label">{label}</Dropdown.Label>
            {!filtered.length && <p className="picker-empty">No matches. Try another name.</p>}
            {filtered.map((o) => (
              <Dropdown.Item
                data-selected={value === o.id}
                key={o.id}
                onSelect={() => onChange(o.id)}
              >
                {o.icon && <img className="provider-logo" src={o.icon} alt="" />}
                <span>
                  <strong>{o.name}</strong>
                  {o.id &&
                    o.id !== o.name &&
                    ['Available model', 'Connected provider'].includes(label) && (
                      <small>{o.id}</small>
                    )}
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
const providerIcon = (id: string) =>
  /codex|openai|chatgpt/i.test(id)
    ? 'openai'
    : /anthropic|claude/i.test(id)
      ? 'anthropic'
      : /google|gemini/i.test(id)
        ? 'google'
        : /nous/i.test(id)
          ? 'nous'
          : /openrouter/i.test(id)
            ? 'openrouter'
            : undefined;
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
        value={provider}
        options={[
          { id: '', name: 'Agent default' },
          ...connected.map((p) => ({
            id: p.id,
            name: p.name,
            icon: providerIcon(p.id) ? `/providers/${providerIcon(p.id)}.png` : undefined,
          })),
        ]}
        onChange={(p) => {
          onChange('', p);
          onOptionsChange?.('', '');
        }}
      />
      <Picker
        label="Available model"
        value={model}
        options={[
          { id: '', name: 'Agent default' },
          ...(selected?.models ?? []).map((id) => ({ id, name: id.split('/').at(-1)! })),
        ]}
        onChange={(m) => {
          onChange(m, provider);
          onOptionsChange?.('', '');
        }}
      />
      {cap?.reasoning && onOptionsChange && (
        <Picker
          label="Reasoning effort"
          value={reasoning}
          options={['', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'].map((id) => ({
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
        Applied to new conversations. Reasoning and speed depend on the model; priority may cost
        more.
      </p>
      {!catalog && !error && <p>Loading connected models…</p>}
      {error && <p role="alert">{error}</p>}
      <details>
        <summary>Custom model ID</summary>
        <label>
          Model ID
          <input value={model} onChange={(e) => onChange(e.target.value, provider)} />
        </label>
        <label>
          Provider
          <input value={provider} onChange={(e) => onChange(model, e.target.value)} />
        </label>
      </details>
    </div>
  );
}
