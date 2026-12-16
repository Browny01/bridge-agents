import { useEffect, useRef, useState } from 'react';
import { Undo2, Trash2, Pencil, Plus, ChevronDown, Check, BookOpen } from 'lucide-react';
import { Button, ProgressBar } from '@bridge/ui';
import { useBridge } from '../lib/store';
import { Group } from './settings-ui';
import './settings-extras.css';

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
  if (s < 7 * 86400) return `${Math.round(s / 86400)} d ago`;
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
  const [saved, setSaved] = useState<'profile' | 'persona'>();
  const savedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [openDiff, setOpenDiff] = useState<string>();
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
  const tokens = estimate(about);
  const meter = tokens > limit ? 'over' : tokens >= limit * 0.8 ? 'near' : 'ok';
  const aboutDirty = about !== String(data.profile ?? '');
  const personaDirty = persona !== String(data.persona ?? '');

  async function save(kind: 'profile' | 'persona', text: string) {
    if (!(await run('memory.write', { kind, text }))) return;
    setSaved(kind);
    clearTimeout(savedTimer.current);
    savedTimer.current = setTimeout(() => setSaved(undefined), 2500);
  }
  useEffect(() => () => clearTimeout(savedTimer.current), []);
  const saveLabel = (kind: 'profile' | 'persona') =>
    saved === kind ? (
      <>
        <Check size={15} /> Saved
      </>
    ) : (
      'Save'
    );

  function toggleDiff(commit: string) {
    const opening = openDiff !== commit;
    setOpenDiff(opening ? commit : undefined);
    if (opening && !diff[commit] && api)
      void api
        .read('memory.show', profile, { commit })
        .then((r) => setDiff((d) => ({ ...d, [commit]: String(r.diff ?? '') })))
        .catch(() => {});
  }

  return (
    <div className="native-memory">
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      <Group
        title="About you"
        description="Shared by all your agents. Keep it to lasting preferences."
      >
        <div className="memory-body">
          <textarea
            className="memory-editor"
            aria-label="About you (user.md)"
            rows={6}
            value={about}
            placeholder="e.g. Use metric units. I work 9 to 5 Pacific time."
            onChange={(e) => setAbout(e.target.value)}
          />
          <div className="memory-meter" data-state={meter}>
            <ProgressBar value={tokens / limit} label="Tokens used" />
            <small aria-live="polite">
              About {tokens} of {limit} tokens
              {meter === 'over' && '. Shorten it to save'}
            </small>
            <Button
              variant="primary"
              disabled={busy || !aboutDirty || tokens > limit}
              onClick={() => void save('profile', about)}
            >
              {saveLabel('profile')}
            </Button>
          </div>
        </div>
      </Group>

      <Group
        title="Persona"
        description="Who this agent is and how it works. Only this agent sees it."
      >
        <div className="memory-body">
          <textarea
            className="memory-editor"
            aria-label="Persona"
            rows={5}
            value={persona}
            placeholder="e.g. You are a concise finance analyst. Lead with the number, then the reason."
            onChange={(e) => setPersona(e.target.value)}
          />
          <div className="memory-meter">
            <span />
            <Button
              variant="primary"
              disabled={busy || !personaDirty}
              onClick={() => void save('persona', persona)}
            >
              {saveLabel('persona')}
            </Button>
          </div>
        </div>
      </Group>

      <Group
        title="Saved memories"
        description="Recalled automatically when relevant. Saving a subject again replaces it."
      >
        <div className="memory-body">
          {(beliefs.length > 0 || adding) && (
            <div className="memory-toolbar">
              {beliefs.length > 4 ? (
                <input
                  aria-label="Search memories"
                  placeholder="Search memories"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              ) : (
                <span />
              )}
              {!adding && (
                <Button onClick={() => setAdding(true)} disabled={busy}>
                  <Plus size={15} />
                  Add memory
                </Button>
              )}
            </div>
          )}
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
              <div className="memory-actions">
                <Button onClick={() => setAdding(false)}>Cancel</Button>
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
            </div>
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
                        void run('memory.forget', {
                          subject: b.subject,
                          shared: b.scope === 'shared',
                        })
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
          {!beliefs.length && !adding && (
            <div className="memory-empty">
              <BookOpen size={22} aria-hidden="true" />
              <strong>Nothing saved yet</strong>
              <span>Tell your agent something to remember in chat, or add a memory yourself.</span>
              <Button onClick={() => setAdding(true)} disabled={busy}>
                <Plus size={15} />
                Add memory
              </Button>
            </div>
          )}
        </div>
      </Group>

      <Group
        title="History"
        description={
          historyAvailable
            ? 'Every change to memory, newest first. Undo adds a new entry, so it can be undone too.'
            : 'Memory and search work without Git. Install Git and restart Bridge Native to enable history and undo.'
        }
      >
        {historyAvailable &&
          (changes.length ? (
            changes.map((c) => (
              <div className="memory-change" key={c.commit}>
                <div className="memory-change-head">
                  <button
                    type="button"
                    className="memory-change-toggle"
                    aria-expanded={openDiff === c.commit}
                    onClick={() => toggleDiff(c.commit)}
                  >
                    <span>{c.message}</span>
                    <time>{when(c.at)}</time>
                    <ChevronDown size={13} aria-hidden="true" />
                  </button>
                  <Button
                    disabled={busy}
                    onClick={() => void run('memory.revert', { commit: c.commit })}
                  >
                    <Undo2 size={14} />
                    Undo
                  </Button>
                </div>
                {openDiff === c.commit && <pre>{diff[c.commit] ?? 'Loading…'}</pre>}
              </div>
            ))
          ) : (
            <p className="s-row s-empty">No changes yet.</p>
          ))}
      </Group>
    </div>
  );
}
