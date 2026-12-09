import { useEffect, useState } from 'react';
import { Clock3, Pencil, Pause, Play, Plus, Zap } from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import { RoutineEditor } from './RoutineEditor';
import { useBridge } from '../lib/store';
export function TaskSummary() {
  const provider = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile);
  const [jobs, setJobs] = useState<Record<string, unknown>[]>([]),
    [error, setError] = useState('');
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<string>(),
    [revision, setRevision] = useState(0),
    [busy, setBusy] = useState(false);
  async function action(action: string, id: string) {
    setBusy(true);
    setError('');
    try {
      const result = await provider!.management!.write(action, profile, { id });
      if (result.error || result.ok === false || result.success === false)
        throw Error(String(result.error ?? 'Routine action failed'));
      setRevision((v) => v + 1);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    let current = true;
    setJobs([]);
    setError('');
    void provider?.management
      ?.read('tasks', profile)
      .then((r) => {
        if (current) setJobs(Array.isArray(r.jobs) ? r.jobs : []);
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [provider, profile, revision]);
  return (
    <section className="routines" aria-label="Routines">
      <h2>Routines</h2>
      {jobs.slice(0, 4).map((job) => (
        <div className="routine-summary" key={String(job.job_id ?? job.id)}>
          <Clock3 size={17} />
          <div>
            <strong>{String(job.name || 'Routine')}</strong>
            <small>
              {job.enabled === false
                ? 'Paused'
                : job.next_run_at
                  ? String(job.next_run_at)
                  : 'Scheduled'}
            </small>
          </div>
          <div className="routine-actions">
            <IconButton
              label={`Edit ${job.name}`}
              onClick={() => setEditing(String(job.job_id ?? job.id))}
            >
              <Pencil size={16} />
            </IconButton>
            <IconButton
              label={`${job.enabled === false ? 'Resume' : 'Pause'} ${job.name}`}
              disabled={busy}
              onClick={() =>
                void action(
                  job.enabled === false ? 'tasks.resume' : 'tasks.pause',
                  String(job.job_id ?? job.id),
                )
              }
            >
              {job.enabled === false ? <Play size={16} /> : <Pause size={16} />}
            </IconButton>
            <IconButton
              label={`Run ${job.name} now`}
              disabled={busy}
              onClick={() => void action('tasks.trigger', String(job.job_id ?? job.id))}
            >
              <Zap size={16} />
            </IconButton>
          </div>
        </div>
      ))}
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      {(editing || creating) && (
        <RoutineEditor
          key={`${profile}:${editing}`}
          id={editing}
          onClose={() => {
            setEditing(undefined);
            setCreating(false);
          }}
          onSaved={() => setRevision((v) => v + 1)}
        />
      )}
      {!jobs.length && (
        <div className="routine-empty-card">
          <Clock3 size={20} />
          <strong>{error ? 'Routines unavailable' : 'No routines yet'}</strong>
          <span>
            {error
              ? 'Open Manage routines for details.'
              : 'Routines run on their own: a morning briefing, a weekly report, a price check.'}
          </span>
        </div>
      )}
      <div className="routine-buttons">
        <Button onClick={() => setCreating(true)}>
          <Plus size={15} />
          Create routine
        </Button>
        <Button
          variant="ghost"
          onClick={() =>
            useBridge.setState({ settings: true, settingsSection: 'tasks', settingsList: false })
          }
        >
          Manage routines
        </Button>
      </div>
    </section>
  );
}
