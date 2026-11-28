import { useEffect, useState } from 'react';
import { Button } from '@bridge/ui';
import { useBridge } from '../lib/store';
import { WorkspaceDialog } from './WorkspaceDialog';
export function RoutineEditor({
  id,
  onClose,
  onSaved,
}: {
  id?: string;
  onClose: () => void;
  onSaved: () => void;
}) {
  const provider = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile);
  const [task, setTask] = useState({ name: '', schedule: '', prompt: '' }),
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
          Schedule
          <input
            required
            disabled={!loaded}
            placeholder="0 8 * * *"
            value={task.schedule}
            onChange={(e) => setTask({ ...task, schedule: e.target.value })}
          />
          <small>Use a cron expression, such as 0 8 * * * for every day at 8:00.</small>
        </label>
        <label>
          Instructions
          <textarea
            required
            rows={7}
            placeholder="Tell your agent what to do each time this routine runs…"
            disabled={!loaded}
            value={task.prompt}
            onChange={(e) => setTask({ ...task, prompt: e.target.value })}
          />
        </label>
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
