import { useEffect, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { LoaderCircle, Palette, Trash2 } from 'lucide-react';
import { Button } from '@bridge/ui';
import type { AgentProfile, BotCustomization } from '@bridge/core';
import { useBridge } from '../lib/store';
import { BotAvatar, defaultLook } from './Brand';
import { AvatarStudio } from './AvatarStudio';
import { ModelPicker } from './ModelPicker';
import { AgentSection, ComputeField, InstructionsField } from './AgentFields';
import { EvolutionSection } from './Evolution';

/** What Bridge knows about an agent before asking its platform for the rest. */
export function startingDraft(bot: AgentProfile): BotCustomization {
  const a = bot.appearance ?? {};
  const fallback = defaultLook(bot.id);
  return {
    title: bot.name,
    description: typeof a.description === 'string' ? a.description : '',
    soul: '',
    model: '',
    provider: '',
    color: a.color || fallback.color,
    shape: a.shape || fallback.shape,
    face: a.face,
    glyph: a.glyph ?? '',
    color2: a.color2 ?? '',
    image: a.image ?? '',
    reasoning: a.reasoning,
    serviceTier: a.serviceTier,
  };
}

/** The selected agent's settings in the right panel: look, name, instructions, model. */
export function AgentPanel() {
  const provider = useBridge((s) => s.provider);
  const status = useBridge((s) => s.status);
  const bot = useBridge((s) => s.profiles.find((p) => p.id === s.profile));
  const native = useBridge(
    (s) => s.connections.find((c) => c.id === s.connectionId)?.provider === 'native',
  );
  const editable = status === 'connected' && !!provider?.configureProfile && !!bot;
  const [draft, setDraft] = useState<BotCustomization>();
  const [saved, setSaved] = useState<BotCustomization>();
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [studio, setStudio] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const botId = bot?.id;
  useEffect(() => {
    const current = useBridge.getState().profiles.find((p) => p.id === botId);
    setStudio(false);
    setError('');
    if (!current) {
      setDraft(undefined);
      setSaved(undefined);
      return;
    }
    const start = startingDraft(current);
    setDraft(start);
    setSaved(start);
    if (!provider?.describeProfile || status !== 'connected') return;
    let live = true;
    setLoading(true);
    void provider
      .describeProfile(current.id)
      .then((described) => {
        if (!live) return;
        const merged = { ...start, ...stripEmpty(described) };
        setDraft(merged);
        setSaved(merged);
      })
      .catch((e) => live && setError(String(e)))
      .finally(() => live && setLoading(false));
    return () => {
      live = false;
    };
  }, [botId, provider, status]);

  if (!bot || !draft)
    return (
      <div className="agent-panel-empty">
        <p>Connect a platform and pick an agent to see its settings.</p>
      </div>
    );
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved);
  const change = (patch: Partial<BotCustomization>) => setDraft((d) => d && { ...d, ...patch });

  async function save() {
    if (!provider?.configureProfile || !draft || !saved || !bot) return;
    if (Boolean(draft.model.trim()) !== Boolean(draft.provider.trim())) {
      setError('Pick both a provider and a model, or leave both on the default.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const sameModel = draft.model === saved.model && draft.provider === saved.provider;
      await provider.configureProfile(
        bot.id,
        {
          ...draft,
          ...(sameModel
            ? { model: '', provider: '' }
            : !draft.model && 'providerManagement' in provider
              ? { useDefaultModel: true }
              : {}),
          title: draft.title.trim() || bot.name,
        },
        useBridge.getState().profiles.find((p) => p.id === bot.id)?.appearanceRevision,
      );
      setSaved(draft);
      await useBridge.getState().refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!provider?.deleteProfile || !bot) return;
    setBusy(true);
    setError('');
    try {
      await provider.deleteProfile(bot.id);
      setConfirm(false);
      const state = useBridge.getState();
      const next = state.profiles.find((p) => p.id !== bot.id);
      if (next) await state.setProfile(next.id);
      else await state.refresh();
    } catch (e) {
      setError(String(e));
      setConfirm(false);
    } finally {
      setBusy(false);
    }
  }

  const model = draft.model
    ? `${draft.model}`
    : bot.model
      ? bot.model.split('/').at(-1)
      : 'Platform default model';
  return (
    <div className="agent-panel">
      <section className="agent-hero">
        <button
          type="button"
          className="agent-hero-avatar"
          aria-label={studio ? 'Close look editor' : 'Change look'}
          aria-expanded={studio}
          disabled={!editable}
          onClick={() => setStudio(!studio)}
        >
          <BotAvatar id={bot.id} appearance={draft} />
          {editable && (
            <span className="agent-hero-badge" aria-hidden="true">
              <Palette size={13} />
            </span>
          )}
        </button>
        <div className="agent-hero-copy">
          <h2>{draft.title || bot.name}</h2>
          <p>{draft.description || 'No description yet'}</p>
          <span className="agent-chip">{model}</span>
        </div>
      </section>
      {!editable && (
        <p className="notice">
          {status === 'connected'
            ? 'This platform manages its own agents. Change them there and they update here.'
            : 'Connect to change this agent.'}
        </p>
      )}
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      <fieldset className="agent-fields" disabled={!editable || busy || loading}>
        {studio && (
          <AgentSection title="Look" hint="Shown in the sidebar, chat and group chats.">
            <AvatarStudio
              id={bot.id}
              name={draft.title}
              look={draft}
              onChange={change}
              allowPhoto={native}
            />
          </AgentSection>
        )}
        <AgentSection title="General">
          <label>
            Name
            <input
              value={draft.title}
              maxLength={80}
              onChange={(e) => change({ title: e.target.value })}
              placeholder={bot.name}
            />
          </label>
          <label>
            Description
            <textarea
              rows={2}
              value={draft.description}
              maxLength={300}
              onChange={(e) => change({ description: e.target.value })}
              placeholder="What this agent is for, in one line"
            />
          </label>
        </AgentSection>
        <AgentSection title="Model" hint="Used for new conversations.">
          <ModelPicker
            model={draft.model}
            provider={draft.provider}
            reasoning={draft.reasoning}
            serviceTier={draft.serviceTier}
            compact
            onChange={(m, p) => change({ model: m, provider: p })}
            onOptionsChange={(reasoning, serviceTier) => change({ reasoning, serviceTier })}
          />
          {native && (
            <ComputeField value={draft.compute} onChange={(compute) => change({ compute })} />
          )}
        </AgentSection>
        <AgentSection
          title="Instructions"
          hint="What it always knows and how it behaves. Applies to new conversations."
          action={loading ? <LoaderCircle size={15} className="spin" /> : undefined}
        >
          <InstructionsField
            value={draft.soul}
            onChange={(soul) => change({ soul })}
            name={draft.title}
            preview
          />
        </AgentSection>
      </fieldset>
      {native && status === 'connected' && <EvolutionSection name={draft.title || bot.name} />}
      {editable && provider?.deleteProfile && (
        <AgentSection
          title="Delete agent"
          tone="danger"
          hint="Removes this agent, its conversations and its routines. Files in its workspace stay on disk."
        >
          <Button variant="danger" disabled={busy} onClick={() => setConfirm(true)}>
            <Trash2 size={15} />
            Delete {draft.title || bot.name}
          </Button>
        </AgentSection>
      )}
      {dirty && editable && (
        <div className="agent-savebar" role="region" aria-label="Unsaved changes">
          <span>Unsaved changes</span>
          <Button variant="ghost" disabled={busy} onClick={() => setDraft(saved)}>
            Discard
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void save()}>
            {busy && <LoaderCircle size={15} className="spin" />}
            Save changes
          </Button>
        </div>
      )}
      <Dialog.Root open={confirm} onOpenChange={(open) => !busy && setConfirm(open)}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="small-dialog confirm-dialog">
            <BotAvatar id={bot.id} appearance={draft} />
            <Dialog.Title>Delete {draft.title || bot.name}?</Dialog.Title>
            <Dialog.Description>
              Its conversations and routines are deleted for good. Files it made in its workspace
              stay on disk.
            </Dialog.Description>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <Button variant="ghost" disabled={busy}>
                  Keep agent
                </Button>
              </Dialog.Close>
              <Button variant="danger" disabled={busy} onClick={() => void remove()}>
                {busy ? <LoaderCircle size={15} className="spin" /> : <Trash2 size={15} />}
                Delete agent
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}

/** Drops fields a platform left empty, so they don't hide what Bridge already knows. */
function stripEmpty(v: Partial<BotCustomization>) {
  return Object.fromEntries(
    Object.entries(v).filter(([k, x]) => x !== undefined && (x !== '' || k === 'soul')),
  ) as Partial<BotCustomization>;
}
