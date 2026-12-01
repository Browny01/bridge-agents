import { useEffect, useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { LoaderCircle, X } from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import type { AgentProfile, BotCustomization } from '@bridge/core';
import { useBridge } from '../lib/store';
import { ModelPicker } from './ModelPicker';
import { BotAvatar } from './Brand';

export function AddBot({
  open,
  onOpenChange,
  profile,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  profile?: AgentProfile;
}) {
  const content = useRef<HTMLDivElement>(null);
  const [name, setName] = useState('');
  const [created, setCreated] = useState<string>();
  const [draft, setDraft] = useState<BotCustomization>({
    title: profile?.name ?? '',
    description: '',
    soul: '',
    model: '',
    provider: '',
    color: profile?.appearance?.color ?? '#8b57e8',
    shape: profile?.appearance?.shape ?? 'circle',
  });
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loaded, setLoaded] = useState(!profile);
  const [originalModel, setOriginalModel] = useState({ model: '', provider: '' });
  const [error, setError] = useState('');
  const provider = useBridge((s) => s.provider);
  const native = useBridge(
    (s) => s.connections.find((c) => c.id === s.connectionId)?.provider === 'native',
  );
  const status = useBridge((s) => s.status);
  const connected = status === 'connected' && !!provider?.createProfile;
  useEffect(() => {
    if (!open || !profile || !provider?.describeProfile) return;
    let current = true;
    setLoading(true);
    setError('');
    void provider
      .describeProfile(profile.id)
      .then((settings) => {
        if (current) {
          setDraft((d) => ({ ...d, ...settings }));
          setOriginalModel({ model: settings.model ?? '', provider: settings.provider ?? '' });
          setLoaded(true);
        }
      })
      .catch((e) => {
        if (current) setError(String(e));
      })
      .finally(() => {
        if (current) setLoading(false);
      });
    return () => {
      current = false;
    };
  }, [open, profile, provider]);
  function change<K extends keyof BotCustomization>(key: K, value: BotCustomization[K]) {
    setDraft((d) => ({ ...d, [key]: value }));
  }
  async function save() {
    if (!provider?.createProfile) return;
    if (Boolean(draft.model.trim()) !== Boolean(draft.provider.trim())) {
      setError('Set both model and provider, or leave both blank.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      let id = profile?.id ?? created;
      if (!id) {
        const result = await provider.createProfile(name.trim(), draft);
        id = result.id;
        setCreated(id);
        if (result.warnings.length) useBridge.setState({ error: result.warnings.join(' ') });
      }
      if (useBridge.getState().provider !== provider)
        throw new Error(
          'Connection changed. Reconnect to the original host to finish editing this agent.',
        );
      if (provider.configureProfile)
        await provider.configureProfile(
          id,
          {
            ...draft,
            ...(profile &&
            draft.model === originalModel.model &&
            draft.provider === originalModel.provider
              ? { model: '', provider: '' }
              : {}),
            title: draft.title.trim() || name.trim() || profile?.name || id,
          },
          profile?.appearanceRevision,
        );
      await useBridge.getState().refresh();
      if (!profile) await useBridge.getState().setProfile(id);
      if (innerWidth < 760) useBridge.setState({ sidebar: false });
      onOpenChange(false);
    } catch (e) {
      setError(`${created ? 'Agent exists. ' : ''}${String(e)}`);
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(value) => {
        if (!busy) onOpenChange(value);
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          ref={content}
          className="small-dialog add-bot-dialog bot-editor"
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            const field = content.current?.querySelector<HTMLElement>(
              'input:not([type="color"]), button:not([aria-label^="Close"])',
            );
            (field ?? content.current)?.focus();
          }}
        >
          <div className="dialog-heading">
            <Dialog.Title>
              {profile ? 'Customize agent' : created ? 'Finish agent setup' : 'New agent'}
            </Dialog.Title>
            <Dialog.Close asChild>
              <IconButton label="Close add agent" disabled={busy}>
                <X size={18} />
              </IconButton>
            </Dialog.Close>
          </div>
          <div className="new-bot-avatar">
            <BotAvatar id={profile?.id ?? (name || 'new')} appearance={draft} />
          </div>
          <Dialog.Description>
            {connected
              ? 'Agent settings are saved on your Hermes host.'
              : status === 'connected'
                ? 'This platform manages its own agents. Add them there and they appear here automatically. To connect another platform, open Settings → Connections.'
                : 'Connect an agent platform to bring your agents into Bridge.'}
          </Dialog.Description>
          {connected ? (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void save();
              }}
            >
              <fieldset disabled={busy || loading || !loaded}>
                {!profile && (
                  <label>
                    Name
                    <input
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                      placeholder="research"
                      required
                      maxLength={64}
                      pattern="[a-zA-Z0-9][a-zA-Z0-9_\-]*"
                      disabled={!!created}
                    />
                  </label>
                )}
                <label>
                  Display name
                  <input
                    value={draft.title}
                    onChange={(e) => change('title', e.target.value)}
                    maxLength={80}
                    placeholder={name || profile?.name}
                  />
                </label>
                <div className="bot-look">
                  <label>
                    Color
                    <input
                      aria-label="Agent color"
                      type="color"
                      value={draft.color}
                      onChange={(e) => change('color', e.target.value)}
                    />
                  </label>
                  <label>
                    Shape
                    <select
                      value={draft.shape}
                      onChange={(e) => change('shape', e.target.value as BotCustomization['shape'])}
                    >
                      <option value="circle">Circle</option>
                      <option value="triangle">Triangle</option>
                      <option value="rounded">Rounded square</option>
                    </select>
                  </label>
                </div>
                <label>
                  Description
                  <textarea
                    value={draft.description}
                    onChange={(e) => change('description', e.target.value)}
                    rows={2}
                  />
                </label>
                <details>
                  <summary>Instructions and model</summary>
                  <label>
                    Instructions
                    <textarea
                      value={draft.soul}
                      onChange={(e) => change('soul', e.target.value)}
                      rows={5}
                    />
                  </label>
                  <ModelPicker
                    reasoning={draft.reasoning}
                    serviceTier={draft.serviceTier}
                    onOptionsChange={(r, t) => {
                      change('reasoning', r);
                      change('serviceTier', t);
                    }}
                    model={draft.model}
                    provider={draft.provider}
                    onChange={(m, p) => {
                      change('model', m);
                      change('provider', p);
                    }}
                  />
                  {native && (
                    <label>
                      Compute
                      <select
                        value={draft.compute ?? 'balanced'}
                        onChange={(e) => change('compute', e.target.value)}
                      >
                        <option value="cheap">Cheap: low effort, steps up only when stuck</option>
                        <option value="balanced">Balanced: steps up when something fails</option>
                        <option value="best">Best: strongest model and effort every step</option>
                      </select>
                    </label>
                  )}
                  <p className="field-hint">
                    Model changes apply to new conversations. Existing conversations retain their
                    model.
                  </p>
                </details>
              </fieldset>
              <Button
                type="submit"
                variant="primary"
                disabled={busy || loading || !loaded || (!profile && !created && !name.trim())}
              >
                {busy || loading ? <LoaderCircle size={16} className="spin" /> : null}
                {profile || created ? 'Save changes' : 'Create agent'}
              </Button>
            </form>
          ) : (
            <Button
              variant="primary"
              onClick={() => {
                onOpenChange(false);
                useBridge.setState({ settings: true, settingsSection: 'connections' });
              }}
            >
              {status === 'connected' ? 'Connect another platform' : 'Connect Hermes'}
            </Button>
          )}
          {error && (
            <p className="notice error" role="alert">
              {error}
            </p>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
