import { useEffect, useState } from 'react';
import { Button } from '@bridge/ui';
import { useBridge } from '../lib/store';
import { WorkspaceDialog } from './WorkspaceDialog';

type Watch = { url?: string; file?: string; check?: string; webhook?: boolean };
type WatchKind = 'none' | 'url' | 'file' | 'check' | 'webhook';

const watchKind = (w?: Watch | null): WatchKind =>
  w?.url ? 'url' : w?.file ? 'file' : w?.check ? 'check' : w?.webhook ? 'webhook' : 'none';

export function RoutineEditor({
  id,
  onClose,
  onSaved,
  advanced = false,
  initial,
}: {
  id?: string;
  /** Prefills a new routine, such as from an example chip. */
  initial?: { name: string; schedule: string; prompt: string };
  onClose: () => void;
  onSaved: () => void;
  /** Watches, scripts and recordings (Bridge Native). */
  advanced?: boolean;
}) {
  const provider = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile);
  const [task, setTask] = useState(initial ?? { name: '', schedule: '', prompt: '' }),
    [script, setScript] = useState(''),
    [kind, setKind] = useState<WatchKind>('none'),
    [target, setTarget] = useState(''),
    [trusted, setTrusted] = useState(false),
    [extra, setExtra] = useState<{ recorded?: boolean; webhook?: string | null }>({}),
    [preview, setPreview] = useState<{ description?: string; next?: string[]; error?: string }>({}),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(Boolean(id)),
    [loaded, setLoaded] = useState(!id);
  useEffect(() => {
    if (!id) return;
    let current = true;
    void provider?.management
      ?.read('task', profile, { id })
      .then((result) => {
        if (!current) return;
        const job = (result.job ?? result) as Record<string, unknown>;
        const schedule = job.schedule as Record<string, unknown>;
        setTask({
          name: String(job.name ?? ''),
          prompt: String(job.prompt ?? ''),
          schedule:
            typeof job.schedule === 'string'
              ? job.schedule
              : String(schedule?.expr ?? schedule?.display ?? ''),
        });
        const watch = job.watch as Watch | null;
        setScript(String(job.script ?? ''));
        setKind(watchKind(watch));
        setTarget(String(watch?.url ?? watch?.file ?? watch?.check ?? ''));
        setTrusted(job.trusted === true);
        setExtra({ recorded: job.recorded === true, webhook: job.webhook as string | null });
        setLoaded(true);
      })
      .catch((e) => {
        if (current) setError(String(e));
      })
      .finally(() => {
        if (current) setBusy(false);
      });
    return () => {
      current = false;
    };
  }, [id, profile, provider]);
  // Read the schedule back as it's typed (Bridge Native understands plain English).
  useEffect(() => {
    if (!advanced || !task.schedule.trim()) {
      setPreview({});
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      void provider?.management
        ?.read('schedule.preview', profile, { when: task.schedule })
        .then((p) => current && setPreview(p as typeof preview))
        .catch((e) => current && setPreview({ error: e instanceof Error ? e.message : String(e) }));
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [advanced, task.schedule, profile, provider]);
  const watch: Watch | null =
    kind === 'none' ? null : kind === 'webhook' ? { webhook: true } : { [kind]: target };
  return (
    <WorkspaceDialog
      compact
      title={id ? 'Edit routine' : 'Create routine'}
      description="Update what your agent does and when it runs."
      onClose={onClose}
    >
      <form
        className="routine-editor popup-body"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError('');
          try {
            const result = await provider!.management!.write(
              id ? 'tasks.update' : 'tasks.create',
              profile,
              {
                ...(id ? { id } : {}),
                ...task,
                ...(advanced ? { script, watch, trusted } : {}),
              },
            );
            if (result.error || result.ok === false || result.success === false)
              throw Error(String(result.error ?? 'Unable to save routine'));
            onSaved();
            onClose();
          } catch (e) {
            setError(String(e));
          } finally {
            setBusy(false);
          }
        }}
      >
        {error && (
          <p role="alert" className="notice error">
            {error}
          </p>
        )}
        {!loaded && !error && <p>Loading routine…</p>}
        <label>
          Name
          <input
            required
            disabled={!loaded}
            placeholder="Morning briefing"
            value={task.name}
            onChange={(e) => setTask({ ...task, name: e.target.value })}
          />
        </label>
        <label>
          {advanced ? 'When' : 'Schedule'}
          <input
            required={!advanced || kind !== 'webhook'}
            disabled={!loaded}
            placeholder={advanced ? 'every weekday at 9am' : '0 8 * * *'}
            value={task.schedule}
            onChange={(e) => setTask({ ...task, schedule: e.target.value })}
          />
          {advanced ? (
            preview.error ? (
              <small className="routine-preview error">{preview.error}</small>
            ) : preview.description ? (
              <small className="routine-preview">
                {preview.description}
                {preview.next?.length ? ` · next: ${preview.next.join(', ')}` : ''}
              </small>
            ) : (
              <small>
                Say it how you would: every 30 minutes · every weekday at 9am · every mon and thu at
                6pm · tomorrow at 3pm · or a cron expression.
              </small>
            )
          ) : (
            <small>Use a cron expression, such as 0 8 * * * for every day at 8:00.</small>
          )}
        </label>
        <label>
          Instructions
          <textarea
            required={!advanced || !script.trim()}
            rows={7}
            placeholder="Tell your agent what to do each time this routine runs…"
            disabled={!loaded}
            value={task.prompt}
            onChange={(e) => setTask({ ...task, prompt: e.target.value })}
          />
        </label>
        {advanced && (
          <details className="routine-advanced" open={kind !== 'none' || Boolean(script)}>
            <summary>Advanced</summary>
            <label>
              Only run when
              <select
                value={kind}
                disabled={!loaded}
                onChange={(e) => {
                  setKind(e.target.value as WatchKind);
                  setTarget('');
                }}
              >
                <option value="none">Always (on schedule)</option>
                <option value="url">A web page changes</option>
                <option value="file">A file or folder changes</option>
                <option value="check">A check script returns something</option>
                <option value="webhook">A webhook is called</option>
              </select>
              <small>Checks run on the schedule above without using any tokens.</small>
            </label>
            {(kind === 'url' || kind === 'file') && (
              <input
                aria-label={kind === 'url' ? 'Page to watch' : 'File or folder to watch'}
                placeholder={kind === 'url' ? 'https://example.com/product' : '~/Downloads'}
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                required
              />
            )}
            {kind === 'check' && (
              <textarea
                aria-label="Check script"
                rows={4}
                placeholder="const r = web.request({url: 'https://…/price'}); return JSON.parse(r.body).price < 900"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                required
              />
            )}
            {kind === 'webhook' && (
              <small>
                {extra.webhook
                  ? `POST to ${extra.webhook}`
                  : 'Save to get the webhook address. Leave "When" empty to run only on webhooks.'}
              </small>
            )}
            <label>
              Script
              <textarea
                rows={5}
                placeholder="Code that runs first and costs no tokens. Its output is the result; empty output stays quiet. If it fails, the agent takes over."
                value={script}
                onChange={(e) => setScript(e.target.value)}
              />
            </label>
            {extra.recorded && id && (
              <Button
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const r = await provider!.management!.write('tasks.compile', profile, { id });
                    setScript(String((r as Record<string, unknown>).script ?? ''));
                  } catch (e) {
                    setError(String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Use the steps from the last successful run
              </Button>
            )}
            <label className="routine-check">
              <input
                type="checkbox"
                checked={trusted}
                onChange={(e) => setTrusted(e.target.checked)}
              />
              My own script: run its shell commands outside the sandbox (for sudo, docker and
              similar)
            </label>
          </details>
        )}
        <footer>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !loaded}>
            {id ? 'Save changes' : 'Create routine'}
          </Button>
        </footer>
      </form>
    </WorkspaceDialog>
  );
}
