import { useEffect, useState } from 'react';
import { Undo2, Trash2, Pencil, Plus, ChevronDown } from 'lucide-react';
import { Button } from '@bridge/ui';
import { useBridge } from '../lib/store';

type Row = Record<string, unknown>;
interface Belief {
  scope: string;
  subject: string;
  text: string;
  provenance: string;
  observed: string;
  source: string;
}
interface Change {
  commit: string;
  at: number;
  message: string;
  files: string[];
}

const estimate = (text: string) => Math.ceil(text.length / 4);

function when(ms: number) {
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' });
}

/** Memory for a Bridge Native agent: user.md, persona, saved beliefs and their history. */
export function NativeMemory({ data, reload }: { data: Row; reload: () => Promise<void> }) {
  const provider = useBridge((s) => s.provider);
  const profile = useBridge((s) => s.profile);
  const [about, setAbout] = useState(String(data.profile ?? ''));
  const [persona, setPersona] = useState(String(data.persona ?? ''));
  const [query, setQuery] = useState('');
  const [editing, setEditing] = useState<string>();
  const [draft, setDraft] = useState('');
  const [adding, setAdding] = useState(false);
  const [fresh, setFresh] = useState({ subject: '', text: '', shared: true });
  const [changes, setChanges] = useState<Change[]>([]);
  const [diff, setDiff] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const beliefs = (Array.isArray(data.beliefs) ? data.beliefs : []) as Belief[];
  const limit = Number(data.profileLimit ?? 600);
  const api = provider?.management;

  // Each editor follows only its own saved value, so a reload after saving one field never wipes
  // unsaved typing in the other.
  useEffect(() => setAbout(String(data.profile ?? '')), [data.profile]);
  useEffect(() => setPersona(String(data.persona ?? '')), [data.persona]);

  const historyAvailable = data.memoryHistory !== false;
  async function loadHistory() {
    if (!api || !historyAvailable) return;
    const r = await api.read('memory.history', profile, { limit: 30 });
    setChanges((r.changes ?? []) as Change[]);
  }
  useEffect(() => {
    void loadHistory().catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profile, api, historyAvailable]);

  async function run(action: string, params: Row) {
    if (!api) return false;
    setBusy(true);
    setError('');
    try {
      await api.write(action, profile, params);
      await reload();
      await loadHistory();
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  const shown = beliefs.filter((b) =>
    `${b.subject} ${b.text}`.toLowerCase().includes(query.trim().toLowerCase()),
  );
  const key = (b: Belief) => `${b.scope}/${b.subject}`;

  return (
    <div className="native-memory">
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      <h3>About you</h3>
      <p className="field-hint">
        Shared by all your agents and part of every conversation, so keep it to lasting preferences.
        Agents add to it when you tell them something about yourself.
      </p>
      <textarea
        className="memory-editor"
        aria-label="About you (user.md)"
        rows={6}
        value={about}
        placeholder="- Use metric units.&#10;- I work 9 to 5 Pacific time."
        onChange={(e) => setAbout(e.target.value)}
      />
      <div className="memory-actions">
        <small className={estimate(about) > limit ? 'over' : ''}>
          About {estimate(about)} of {limit} tokens
        </small>
        <Button
          variant="primary"
          disabled={busy || about === String(data.profile ?? '') || estimate(about) > limit}
          onClick={() => void run('memory.write', { kind: 'profile', text: about })}
        >
          Save
        </Button>
      </div>

      <h3>Persona</h3>
      <p className="field-hint">Who this agent is and how it works. Only this agent sees it.</p>
      <textarea
        className="memory-editor"
        aria-label="Persona"
        rows={5}
        value={persona}
        onChange={(e) => setPersona(e.target.value)}
      />
      <div className="memory-actions">
        <span />
        <Button
          variant="primary"
          disabled={busy || persona === String(data.persona ?? '')}
          onClick={() => void run('memory.write', { kind: 'persona', text: persona })}
        >
          Save
        </Button>
      </div>

      <div className="memory-heading">
        <h3>Saved memories</h3>
        <Button onClick={() => setAdding((v) => !v)} disabled={busy}>
          <Plus size={15} />
          Add
        </Button>
      </div>
      <p className="field-hint">
        Recalled automatically when a message is about them. Saving a subject again replaces it.{' '}
        {historyAvailable && 'The old version stays in the history below.'}
      </p>
      {adding && (
        <div className="memory-new">
          <input
            aria-label="Subject"
            placeholder="Subject, such as Coffee or Deploys"
            value={fresh.subject}
            onChange={(e) => setFresh({ ...fresh, subject: e.target.value })}
          />
          <textarea
            aria-label="What to remember"
            rows={3}
            placeholder="What to remember"
            value={fresh.text}
            onChange={(e) => setFresh({ ...fresh, text: e.target.value })}
          />
          <label className="memory-check">
            <input
              type="checkbox"
              checked={fresh.shared}
              onChange={(e) => setFresh({ ...fresh, shared: e.target.checked })}
            />
            All agents can recall this
          </label>
          <Button
            variant="primary"
            disabled={busy || !fresh.subject.trim() || !fresh.text.trim()}
            onClick={async () => {
              if (await run('memory.write', { kind: 'belief', ...fresh })) {
                setFresh({ subject: '', text: '', shared: true });
                setAdding(false);
              }
            }}
          >
            Save memory
          </Button>
        </div>
      )}
      {beliefs.length > 4 && (
        <input
          aria-label="Search memories"
          placeholder="Search memories"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      )}
      {shown.map((b) => (
        <div className="memory-item" key={key(b)}>
          <div className="memory-item-head">
            <strong>{b.subject}</strong>
            <span className="memory-badge">
              {b.scope === 'shared' ? 'All agents' : 'This agent'}
            </span>
            <small>
              {[b.provenance && `from ${b.provenance}`, b.observed].filter(Boolean).join(' · ')}
            </small>
          </div>
          {editing === key(b) ? (
            <>
              <textarea
                aria-label={`Edit ${b.subject}`}
                rows={3}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
              />
              <div className="memory-actions">
                <Button onClick={() => setEditing(undefined)}>Cancel</Button>
                <Button
                  variant="primary"
                  disabled={busy || !draft.trim()}
                  onClick={async () => {
                    if (
                      await run('memory.write', {
                        kind: 'belief',
                        subject: b.subject,
                        text: draft,
                        shared: b.scope === 'shared',
                      })
                    )
                      setEditing(undefined);
                  }}
                >
                  Save
                </Button>
              </div>
            </>
          ) : (
            <>
              <p>{b.text}</p>
              <div className="memory-actions">
                <span />
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    setEditing(key(b));
                    setDraft(b.text);
                  }}
                >
                  <Pencil size={14} />
                  Edit
                </Button>
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() =>
                    void run('memory.forget', { subject: b.subject, shared: b.scope === 'shared' })
                  }
                >
                  <Trash2 size={14} />
                  Forget
                </Button>
              </div>
            </>
          )}
        </div>
      ))}
      {!beliefs.length && <p className="muted">Nothing saved yet.</p>}

      <h3>History</h3>
      <p className="field-hint">
        {historyAvailable
          ? 'Every change to memory, newest first. Undoing a change adds a new entry, so it can be undone too.'
          : 'Memory and search work without Git. Install Git and restart Bridge Native to enable history and undo.'}
      </p>
      {historyAvailable &&
        changes.map((c) => (
          <details
            className="memory-change"
            key={c.commit}
            onToggle={(e) => {
              if ((e.target as HTMLDetailsElement).open && !diff[c.commit] && api)
                void api
                  .read('memory.show', profile, { commit: c.commit })
                  .then((r) => setDiff((d) => ({ ...d, [c.commit]: String(r.diff ?? '') })))
                  .catch(() => {});
            }}
          >
            <summary>
              <span>{c.message}</span>
              <time>{when(c.at)}</time>
              <ChevronDown size={13} />
            </summary>
            <pre>{diff[c.commit] ?? 'Loading…'}</pre>
            <Button disabled={busy} onClick={() => void run('memory.revert', { commit: c.commit })}>
              <Undo2 size={14} />
              Undo this change
            </Button>
          </details>
        ))}
    </div>
  );
}
