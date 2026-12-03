import { useCallback, useEffect, useState } from 'react';
import {
  Check,
  ChevronDown,
  CircleAlert,
  CircleCheck,
  LoaderCircle,
  Sparkles,
  Undo2,
  X,
} from 'lucide-react';
import { Button } from '@bridge/ui';
import { useBridge } from '../lib/store';
import { AgentSection } from './AgentFields';

interface LearnedSkill {
  name: string;
  description: string;
  status: 'proposed' | 'approved' | string;
  uses: number;
  first: string;
  last: string;
  test?: { ok?: boolean; output?: string; error?: string; at?: number } | null;
  args?: Record<string, unknown> | null;
  script: string;
}
interface MemoryChange {
  commit: string;
  at: number;
  message: string;
}
interface Evolution {
  skills: LearnedSkill[];
  memory: MemoryChange[];
  lastRun?: number | null;
  running?: boolean;
  nightly?: boolean;
  hour?: number;
}

function ago(ms: number) {
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' });
}

const hourLabel = (h: number) =>
  new Date(2000, 0, 1, h).toLocaleTimeString([], { hour: 'numeric' }).toLowerCase();

/** "Learner: consolidate shared memory (4 → 2 notes)" → "Tidied shared memory: 4 → 2 notes". */
function memoryLabel(message: string) {
  const m = /consolidate (.+?) \((.+)\)/.exec(message);
  return m ? `Tidied ${m[1]}: ${m[2]}` : message.replace(/^Learner: /, '');
}

/** What a Bridge Native agent learned: skills from repeated steps, and memory tidy-ups. */
export function EvolutionSection({ name }: { name: string }) {
  const provider = useBridge((s) => s.provider);
  const profile = useBridge((s) => s.profile);
  const api = provider?.management;
  const [data, setData] = useState<Evolution>();
  const [busy, setBusy] = useState('');
  const [open, setOpen] = useState<string>();
  const [error, setError] = useState('');

  const load = useCallback(async () => {
    if (!api) return;
    const r = (await api.read('evolution', profile)) as unknown as Evolution;
    setData(r);
    return r;
  }, [api, profile]);

  useEffect(() => {
    setData(undefined);
    void load().catch(() => {});
  }, [load]);

  // While the learner runs, check back every few seconds.
  useEffect(() => {
    if (!data?.running) return;
    const t = setTimeout(() => void load().catch(() => {}), 2500);
    return () => clearTimeout(t);
  }, [data, load]);

  async function act(action: string, params: Record<string, unknown>, key: string) {
    if (!api) return;
    setBusy(key);
    setError('');
    try {
      await api.write(action, profile, params);
      if (action === 'evolution.run') setData((d) => d && { ...d, running: true });
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy('');
    }
  }

  if (!api) return null;
  const skills = data?.skills ?? [];
  const memory = data?.memory ?? [];
  const proposed = skills.filter((s) => s.status === 'proposed').length;
  const running = data?.running || busy === 'run';
  const schedule =
    data?.nightly === false
      ? 'Runs when you ask.'
      : `Runs nightly at ${hourLabel(data?.hour ?? 3)}.`;
  return (
    <AgentSection
      title={proposed ? `What it learned · ${proposed} new` : 'What it learned'}
      hint={`Skills from tasks ${name} repeats, and memory tidy-ups. ${schedule}${data?.lastRun ? ` Last run ${ago(data.lastRun)}.` : ''}`}
      action={
        <Button
          variant="ghost"
          disabled={running}
          onClick={() => void act('evolution.run', {}, 'run')}
        >
          {running ? <LoaderCircle size={14} className="spin" /> : <Sparkles size={14} />}
          {running ? 'Learning…' : 'Learn now'}
        </Button>
      }
    >
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      {data && !skills.length && !memory.length && (
        <p className="evolution-empty">
          Nothing yet. When {name} does the same task in two conversations, it shows up here as a
          skill to approve.
        </p>
      )}
      {skills.length > 0 && (
        <ul className="evolution-list" aria-label="Learned skills">
          {skills.map((s) => {
            const tested = s.test?.ok === true;
            const expanded = open === s.name;
            return (
              <li key={s.name} className={`evolution-item ${s.status}`}>
                <div className="evolution-head">
                  <div>
                    <strong>{s.name}</strong>
                    <p>{s.description}</p>
                  </div>
                  <span className={`evolution-status ${s.status}`}>
                    {s.status === 'approved' ? 'On' : 'Proposed'}
                  </span>
                </div>
                <div className="evolution-meta">
                  <span>
                    Used {s.uses} times{s.last ? ` · last ${s.last}` : ''}
                  </span>
                  <span className={`evolution-test ${tested ? 'ok' : 'failed'}`}>
                    {tested ? <CircleCheck size={13} /> : <CircleAlert size={13} />}
                    {tested ? 'Test passed' : 'Test needs you'}
                  </span>
                </div>
                <button
                  type="button"
                  className="evolution-toggle"
                  aria-expanded={expanded}
                  onClick={() => setOpen(expanded ? undefined : s.name)}
                >
                  <ChevronDown size={14} />
                  {expanded ? 'Hide script' : 'Show script and test'}
                </button>
                {expanded && (
                  <div className="evolution-detail">
                    <pre>
                      <code>{s.script.trim()}</code>
                    </pre>
                    {s.args && Object.keys(s.args).length > 0 && (
                      <p>
                        Tested with <code>{JSON.stringify(s.args)}</code>
                      </p>
                    )}
                    {s.test?.error && <p className="evolution-error">{s.test.error}</p>}
                    {s.test?.ok && s.test.output && (
                      <pre className="evolution-output">{s.test.output}</pre>
                    )}
                  </div>
                )}
                <div className="evolution-actions">
                  {s.status === 'proposed' && (
                    <Button
                      variant="primary"
                      disabled={!!busy}
                      onClick={() =>
                        void act('evolution.approve', { name: s.name }, `approve:${s.name}`)
                      }
                    >
                      {busy === `approve:${s.name}` ? (
                        <LoaderCircle size={14} className="spin" />
                      ) : (
                        <Check size={14} />
                      )}
                      Approve
                    </Button>
                  )}
                  <Button
                    variant="ghost"
                    disabled={!!busy}
                    onClick={() => void act('evolution.test', { name: s.name }, `test:${s.name}`)}
                  >
                    {busy === `test:${s.name}` && <LoaderCircle size={14} className="spin" />}
                    Test again
                  </Button>
                  <Button
                    variant="ghost"
                    disabled={!!busy}
                    onClick={() =>
                      void act('evolution.remove', { name: s.name }, `remove:${s.name}`)
                    }
                  >
                    <X size={14} />
                    {s.status === 'approved' ? 'Remove' : 'Dismiss'}
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {memory.length > 0 && (
        <ul className="evolution-list compact" aria-label="Memory tidy-ups">
          {memory.slice(0, 5).map((c) => (
            <li key={c.commit} className="evolution-row">
              <span>
                {memoryLabel(c.message)}
                <small>{ago(c.at)}</small>
              </span>
              <Button
                variant="ghost"
                disabled={!!busy}
                onClick={() => void act('memory.revert', { commit: c.commit }, `undo:${c.commit}`)}
              >
                <Undo2 size={14} />
                Undo
              </Button>
            </li>
          ))}
        </ul>
      )}
    </AgentSection>
  );
}
