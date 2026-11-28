import { lazy, Suspense, useMemo, useState } from 'react';
import {
  Check,
  CircleAlert,
  Clipboard,
  LoaderCircle,
  Play,
  Plus,
  Square,
  Trash2,
  Users,
  Workflow,
} from 'lucide-react';
import { Button } from '@bridge/ui';
import type { RunStep, Team, TeamRun } from '@bridge/agents';
import { WorkspaceDialog } from './WorkspaceDialog';
import { BotAvatar } from './Brand';
import { connectedAgents, useBridge, type ConnectedAgent } from '../lib/store';
import { newTeam, useTeams } from '../lib/teams';
const Markdown = lazy(() => import('./Markdown'));

const statusText: Record<TeamRun['status'], string> = {
  planning: 'The lead is planning…',
  running: 'Agents are working…',
  synthesizing: 'The lead is combining the results…',
  done: 'Finished',
  error: 'Stopped by an error',
  cancelled: 'Stopped',
};
const stepIcon = (status: RunStep['status']) =>
  status === 'running' ? (
    <LoaderCircle size={15} className="spin" />
  ) : status === 'done' ? (
    <Check size={15} />
  ) : status === 'pending' ? (
    <span className="step-dot" />
  ) : (
    <CircleAlert size={15} />
  );

function Answer({ text }: { text: string }) {
  return (
    <Suspense fallback={<p>{text}</p>}>
      <Markdown text={text} />
    </Suspense>
  );
}

export function Teams({ onClose }: { onClose: () => void }) {
  const { teams, runs, asks, save, remove, start, stop, clear, answer } = useTeams();
  // Re-read when connections change.
  useBridge((s) => s.backgroundProfiles);
  useBridge((s) => s.profiles);
  const agents = connectedAgents();
  const [selected, setSelected] = useState<string | undefined>(teams[0]?.id);
  const [goal, setGoal] = useState('');
  const team = teams.find((t) => t.id === selected);
  const run = team ? runs[team.id] : undefined;
  const active = run && ['planning', 'running', 'synthesizing'].includes(run.status);
  const byKey = useMemo(() => new Map(agents.map((a) => [a.key, a])), [agents]);
  const platforms = new Set(agents.map((a) => a.platform));

  function create() {
    const t = newTeam();
    const [first, second] = agents;
    t.lead = first?.key ?? '';
    t.members = [first?.key, second?.key].filter((k): k is string => !!k);
    save(t);
    setSelected(t.id);
  }
  const update = (patch: Partial<Team>) => team && save({ ...team, ...patch });
  const toggleMember = (key: string) => {
    if (!team) return;
    const members = team.members.includes(key)
      ? team.members.filter((k) => k !== key)
      : [...team.members, key];
    update({ members, lead: members.includes(team.lead) ? team.lead : (members[0] ?? '') });
  };
  const ready = !!team && team.members.length >= 2 && byKey.has(team.lead);

  return (
    <WorkspaceDialog
      title="Agent teams"
      description="Agents from any platform, working on one goal together."
      onClose={onClose}
    >
      <div className="popup-body team-workspace">
        <div className="team-tabs" role="tablist" aria-label="Teams">
          {teams.map((t) => (
            <button
              key={t.id}
              role="tab"
              aria-selected={t.id === selected}
              onClick={() => setSelected(t.id)}
            >
              <Users size={15} />
              {t.name}
            </button>
          ))}
          <button className="team-new" onClick={create} disabled={agents.length < 2}>
            <Plus size={15} />
            New team
          </button>
        </div>

        {agents.length < 2 && (
          <p className="callout" role="note">
            <CircleAlert size={17} />
            <span>
              Connect at least two agents first (Settings → Connections). They can come from
              different platforms.
            </span>
          </p>
        )}

        {!team && agents.length >= 2 && (
          <div className="team-empty">
            <Workflow size={30} />
            <h3>Put your agents to work together</h3>
            <p>
              A team splits a goal between agents, even across platforms. Hermes can research while
              an OpenClaw agent drafts and a local model reviews.
            </p>
            <Button variant="primary" onClick={create}>
              Create a team
            </Button>
          </div>
        )}

        {team && (
          <>
            <section className="team-card" aria-label="Team setup">
              <div className="team-card-head">
                <input
                  className="team-name"
                  aria-label="Team name"
                  value={team.name}
                  maxLength={60}
                  onChange={(e) => update({ name: e.target.value })}
                />
                <button
                  className="icon-button"
                  aria-label={`Delete team ${team.name}`}
                  onClick={() => {
                    remove(team.id);
                    setSelected(teams.find((t) => t.id !== team.id)?.id);
                  }}
                >
                  <Trash2 size={16} />
                </button>
              </div>
              <h4>
                Members <small>{platforms.size > 1 ? `${platforms.size} platforms` : ''}</small>
              </h4>
              <div className="team-members">
                {agents.map((a: ConnectedAgent) => {
                  const on = team.members.includes(a.key);
                  return (
                    <label key={a.key} className={on ? 'selected' : ''}>
                      <input type="checkbox" checked={on} onChange={() => toggleMember(a.key)} />
                      <BotAvatar id={a.profile} appearance={a.appearance} small />
                      <span>
                        {a.label}
                        <small>{a.platform}</small>
                      </span>
                      {on && <Check size={16} />}
                    </label>
                  );
                })}
              </div>
              <div className="team-options">
                <label>
                  Lead
                  <select
                    value={team.lead}
                    onChange={(e) => update({ lead: e.target.value })}
                    aria-label="Team lead"
                  >
                    {team.members.map((key) => (
                      <option key={key} value={key}>
                        {byKey.get(key)?.label ?? 'Offline agent'}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  How they work
                  <select
                    value={team.mode}
                    aria-label="Team mode"
                    onChange={(e) => update({ mode: e.target.value as Team['mode'] })}
                  >
                    <option value="plan">Split the work, then combine</option>
                    <option value="roundtable">Roundtable discussion</option>
                  </select>
                </label>
                {team.mode === 'roundtable' && (
                  <label>
                    Rounds
                    <select
                      value={team.rounds}
                      aria-label="Rounds"
                      onChange={(e) => update({ rounds: Number(e.target.value) })}
                    >
                      {[1, 2, 3, 4].map((n) => (
                        <option key={n}>{n}</option>
                      ))}
                    </select>
                  </label>
                )}
                <label>
                  Agents asking each other
                  <select
                    value={team.peerAsk}
                    aria-label="Agents asking each other"
                    onChange={(e) => update({ peerAsk: e.target.value as Team['peerAsk'] })}
                  >
                    <option value="ask">Ask me each time</option>
                    <option value="auto">Allow automatically</option>
                    <option value="off">Not allowed</option>
                  </select>
                </label>
              </div>
            </section>

            <section className="team-card" aria-label="Run">
              <textarea
                aria-label="Team goal"
                placeholder={
                  team.mode === 'plan'
                    ? 'What should the team get done? e.g. Research competitors, then draft a one-page summary.'
                    : 'What should the team discuss? e.g. Pick a name for the new product.'
                }
                value={goal}
                rows={3}
                disabled={!!active}
                onChange={(e) => setGoal(e.target.value)}
              />
              <div className="team-run-bar">
                {active ? (
                  <Button onClick={() => stop(team.id)}>
                    <Square size={14} />
                    Stop
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    disabled={!ready || !goal.trim()}
                    onClick={() => void start(team, goal.trim())}
                  >
                    <Play size={14} />
                    Run team
                  </Button>
                )}
                {!ready && <small>Pick at least two connected members.</small>}
                {run && !active && (
                  <Button variant="ghost" onClick={() => clear(team.id)}>
                    Clear
                  </Button>
                )}
              </div>

              {asks
                .filter((a) => a.teamId === team.id)
                .map((a) => (
                  <div className="team-ask" key={a.id} role="alert">
                    <strong>
                      {a.from} wants to ask {a.to}
                    </strong>
                    <p>{a.task}</p>
                    <div>
                      <Button variant="primary" onClick={() => answer(a.id, true)}>
                        Allow
                      </Button>
                      <Button onClick={() => answer(a.id, false)}>Deny</Button>
                    </div>
                  </div>
                ))}

              {run && (
                <div className="team-run" aria-live="polite">
                  <p className="team-status" data-status={run.status}>
                    {active && <LoaderCircle size={14} className="spin" />} {statusText[run.status]}
                  </p>
                  {run.note && <p className="field-hint">{run.note}</p>}
                  {run.error && (
                    <p className="notice error" role="alert">
                      {run.error}
                    </p>
                  )}
                  <ol className="team-steps">
                    {run.steps.map((step) => (
                      <li key={step.id} data-status={step.status}>
                        <div className="team-step-head">
                          <span className="team-step-icon">{stepIcon(step.status)}</span>
                          <strong>{step.agent}</strong>
                          <span>{step.task}</span>
                        </div>
                        {(step.output || step.error || step.asks.length > 0) && (
                          <details open={step.status === 'running'}>
                            <summary>
                              {step.status === 'done'
                                ? 'Result'
                                : step.status === 'running'
                                  ? 'Working…'
                                  : 'Details'}
                            </summary>
                            {step.asks.map((ask, i) => (
                              <blockquote className="team-peer" key={i}>
                                <strong>
                                  {step.agent} → {ask.to}
                                </strong>
                                <p>{ask.task}</p>
                                {ask.output && <Answer text={ask.output} />}
                              </blockquote>
                            ))}
                            {step.error && <p className="notice error">{step.error}</p>}
                            {step.output && <Answer text={step.output} />}
                          </details>
                        )}
                      </li>
                    ))}
                  </ol>
                  {run.turns.length > 0 && (
                    <ol className="team-steps">
                      {run.turns.map((turn, i) => (
                        <li key={i} data-status="done">
                          <div className="team-step-head">
                            <span className="team-step-icon">
                              <Check size={15} />
                            </span>
                            <strong>{turn.agent}</strong>
                            <span>round {turn.round}</span>
                          </div>
                          <details open>
                            <summary>Said</summary>
                            <Answer text={turn.text} />
                          </details>
                        </li>
                      ))}
                    </ol>
                  )}
                  {run.final && (
                    <div className="team-final">
                      <div className="team-final-head">
                        <h4>Final answer</h4>
                        <button
                          className="icon-button"
                          aria-label="Copy final answer"
                          onClick={() => void navigator.clipboard.writeText(run.final)}
                        >
                          <Clipboard size={15} />
                        </button>
                      </div>
                      <Answer text={run.final} />
                    </div>
                  )}
                </div>
              )}
            </section>
          </>
        )}
      </div>
    </WorkspaceDialog>
  );
}
