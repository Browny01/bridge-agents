import { useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { ArrowLeft, ChevronRight, LoaderCircle, X } from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import type { BotCustomization } from '@bridge/core';
import { useBridge } from '../lib/store';
import { keepSettingsFocus } from '../lib/settingsFocus';
import { agentId, agentTemplates, type AgentTemplate } from '../lib/agentTemplates';
import { BotAvatar } from './Brand';
import { AvatarStudio } from './AvatarStudio';
import { ModelPicker } from './ModelPicker';
import { AgentSection, ComputeField, InstructionsField } from './AgentFields';

function fromTemplate(t: AgentTemplate): BotCustomization {
  return {
    title: t.id === 'blank' ? '' : t.name,
    description: t.id === 'blank' ? '' : t.description,
    soul: t.instructions,
    model: '',
    provider: '',
    glyph: '',
    color2: '',
    image: '',
    ...t.look,
    ...(t.compute ? { compute: t.compute } : {}),
  };
}

/** Make an agent: pick a starting point, then name it, give it a look and instructions. */
export function NewAgent({ onClose }: { onClose: () => void }) {
  const content = useRef<HTMLDivElement>(null);
  const provider = useBridge((s) => s.provider);
  const status = useBridge((s) => s.status);
  const native = useBridge(
    (s) => s.connections.find((c) => c.id === s.connectionId)?.provider === 'native',
  );
  const connected = status === 'connected' && !!provider?.createProfile;
  const [template, setTemplate] = useState<AgentTemplate>();
  const [draft, setDraft] = useState<BotCustomization>();
  const [created, setCreated] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const change = (patch: Partial<BotCustomization>) => setDraft((d) => d && { ...d, ...patch });
  const name = draft?.title.trim() ?? '';

  async function create() {
    if (!provider?.createProfile || !draft || !name) return;
    if (Boolean(draft.model.trim()) !== Boolean(draft.provider.trim())) {
      setError('Pick both a provider and a model, or leave both on the default.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      let id = created;
      if (!id) {
        const taken = useBridge.getState().profiles.map((p) => p.id);
        const result = await provider.createProfile(agentId(name, taken), draft);
        id = result.id;
        setCreated(id);
        if (result.warnings.length) useBridge.setState({ error: result.warnings.join(' ') });
      }
      if (useBridge.getState().provider !== provider)
        throw new Error('The connection changed. Reconnect to finish setting up this agent.');
      await provider.configureProfile?.(id, { ...draft, title: name });
      await useBridge.getState().refresh();
      await useBridge.getState().setProfile(id);
      if (innerWidth < 760) useBridge.setState({ sidebar: false });
      onClose();
    } catch (e) {
      setError(`${created ? 'The agent exists but some settings did not save. ' : ''}${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open onOpenChange={(open) => !open && !busy && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          ref={content}
          className={`new-agent-dialog ${draft ? 'details' : 'pick'}`}
          onCloseAutoFocus={keepSettingsFocus}
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            content.current?.querySelector<HTMLElement>('.template-card, input')?.focus();
          }}
        >
          <div className="dialog-heading">
            {draft && !created ? (
              <IconButton
                label="Back to templates"
                disabled={busy}
                onClick={() => {
                  setDraft(undefined);
                  setError('');
                }}
              >
                <ArrowLeft size={18} />
              </IconButton>
            ) : null}
            <Dialog.Title>{created ? 'Finish setting up' : 'New agent'}</Dialog.Title>
            <Dialog.Close asChild>
              <IconButton label="Close new agent" disabled={busy}>
                <X size={18} />
              </IconButton>
            </Dialog.Close>
          </div>
          {!connected ? (
            <>
              <Dialog.Description>
                {status === 'connected'
                  ? 'This platform manages its own agents. Add them there and they appear here automatically.'
                  : 'Connect an agent platform to make agents.'}
              </Dialog.Description>
              <Button
                variant="primary"
                onClick={() => {
                  onClose();
                  useBridge.setState({
                    settings: true,
                    settingsSection: 'connections',
                    settingsList: false,
                  });
                }}
              >
                {status === 'connected' ? 'Connect another platform' : 'Connect a platform'}
              </Button>
            </>
          ) : !draft ? (
            <>
              <Dialog.Description>
                Pick a starting point. You can change everything on the next step and later.
              </Dialog.Description>
              <div className="template-grid">
                {agentTemplates.map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    className="template-card"
                    onClick={() => {
                      setTemplate(t);
                      setDraft(fromTemplate(t));
                    }}
                  >
                    <BotAvatar id={t.id} appearance={t.look} />
                    <span>
                      <strong>{t.name}</strong>
                      <small>{t.description}</small>
                    </span>
                    <ChevronRight size={16} aria-hidden="true" />
                  </button>
                ))}
              </div>
            </>
          ) : (
            <form
              className="new-agent-body"
              onSubmit={(e) => {
                e.preventDefault();
                void create();
              }}
            >
              <Dialog.Description className="sr-only">
                Name the agent, choose its look, and write its instructions.
              </Dialog.Description>
              <aside className="new-agent-preview" aria-label="Preview">
                <BotAvatar id={name || 'new'} appearance={draft} />
                <strong>{name || 'Your agent'}</strong>
                <span>{draft.description || 'Add a description'}</span>
                <div className="preview-bubble">
                  Hi, I’m {name || 'your new agent'}.{' '}
                  {draft.description ? draft.description : 'Tell me what you need.'}
                </div>
                {template && template.id !== 'blank' && <small>Started from {template.name}</small>}
              </aside>
              <fieldset className="agent-fields" disabled={busy}>
                <AgentSection title="Name and purpose">
                  <label>
                    Name
                    <input
                      autoFocus
                      required
                      value={draft.title}
                      maxLength={80}
                      disabled={!!created}
                      onChange={(e) => change({ title: e.target.value })}
                      placeholder="e.g. Travel planner"
                    />
                  </label>
                  <label>
                    Description
                    <textarea
                      rows={2}
                      maxLength={300}
                      value={draft.description}
                      onChange={(e) => change({ description: e.target.value })}
                      placeholder="What this agent is for, in one line"
                    />
                  </label>
                </AgentSection>
                <AgentSection title="Look">
                  <AvatarStudio
                    id={name || 'new'}
                    name={name}
                    look={draft}
                    onChange={change}
                    allowPhoto={native}
                  />
                </AgentSection>
                <AgentSection title="Instructions" hint="You can edit these any time.">
                  <InstructionsField
                    value={draft.soul}
                    onChange={(soul) => change({ soul })}
                    name={name}
                    rows={7}
                  />
                </AgentSection>
                <details className="agent-model-details">
                  <summary>
                    Model
                    <small>{draft.model || 'Platform default'}</small>
                  </summary>
                  <ModelPicker
                    model={draft.model}
                    provider={draft.provider}
                    reasoning={draft.reasoning}
                    serviceTier={draft.serviceTier}
                    onChange={(m, p) => change({ model: m, provider: p })}
                    onOptionsChange={(reasoning, serviceTier) => change({ reasoning, serviceTier })}
                  />
                  {native && (
                    <ComputeField
                      value={draft.compute}
                      onChange={(compute) => change({ compute })}
                    />
                  )}
                </details>
              </fieldset>
              {error && (
                <p className="notice error" role="alert">
                  {error}
                </p>
              )}
              <div className="dialog-actions new-agent-actions">
                <Button type="submit" variant="primary" disabled={busy || !name}>
                  {busy && <LoaderCircle size={16} className="spin" />}
                  {created ? 'Save and open' : 'Create agent'}
                </Button>
              </div>
            </form>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
