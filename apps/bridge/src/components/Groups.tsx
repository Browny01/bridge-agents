import { lazy, Suspense, useEffect, useState } from 'react';
import { Users, Square, Check, ChevronRight, TriangleAlert } from 'lucide-react';
import { useBridge } from '../lib/store';
import { BotAvatar } from './Brand';
import { WorkspaceDialog } from './WorkspaceDialog';
const Markdown = lazy(() => import('./Markdown'));
import { Artifacts, visibleMessage } from './Artifacts';
type Row = Record<string, unknown>;
export function Groups({ onClose }: { onClose: () => void }) {
  const provider = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile),
    profiles = useBridge((s) => s.profiles);
  const [rooms, setRooms] = useState<Row[]>([]),
    [room, setRoom] = useState<Row>(),
    [members, setMembers] = useState<string[]>([]),
    [name, setName] = useState(''),
    [text, setText] = useState(''),
    [events, setEvents] = useState<Row[]>([]),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [caps, setCaps] = useState<Row>({});
  const [driver, setDriver] = useState<Row>({});
  const api = provider?.management;
  useEffect(() => {
    let current = true;
    setRooms([]);
    setRoom(undefined);
    if (!api) return;
    void Promise.all([api.read('groups', profile), api.read('groupCapabilities', profile)])
      .then(([r, c]) => {
        if (current) {
          setRooms((r.rooms ?? []) as Row[]);
          setCaps(c);
        }
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [api, profile]);
  useEffect(() => {
    if (!room || !api) return;
    let current = true,
      cursor = 0;
    setEvents([]);
    let timer: ReturnType<typeof setTimeout>;
    async function load() {
      try {
        const r = await api!.read('groupLog', profile, {
          room_id: room!.room_id,
          since_seq: cursor,
          limit: 100,
        });
        if (!current) return;
        const state = await api!.read('groupState', profile, { room_id: room!.room_id });
        if (!current) return;
        setDriver((state.driver_status ?? {}) as Row);
        cursor = Number(r.cursor ?? cursor);
        setEvents((previous) => {
          const all = new Map(previous.map((e) => [e.event_id, e]));
          for (const e of (r.events as Row[]) ?? []) all.set(e.event_id, e);
          return [...all.values()];
        });
        timer = setTimeout(() => void load(), r.has_more ? 0 : 2500);
      } catch (e) {
        if (current) {
          setError(String(e));
          timer = setTimeout(() => void load(), 10000);
        }
      }
    }
    void load();
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [room, api, profile]);
  async function create() {
    if (!api) return;
    setBusy(true);
    setError('');
    try {
      const r = await api.write('group.create', profile, {
        room_id: crypto.randomUUID(),
        name,
        members: members.map((id) => ({
          member_id: id,
          handle: id,
          profile: id,
          display_name: profiles.find((p) => p.id === id)?.name,
        })),
      });
      setRoom(r.room as Row);
      setRooms((previous) => [r.room as Row, ...previous]);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <WorkspaceDialog
        title={String(room?.name ?? 'Group chats')}
        description={
          room
            ? 'A shared conversation with your bots.'
            : 'Bring your agents together in one conversation.'
        }
        onClose={onClose}
      >
        <div className="popup-body group-workspace">
          {error && (
            <p role="alert" className="error">
              {error}
            </p>
          )}
          {!room ? (
            <>
              {rooms.length > 0 && (
                <>
                  <h3 className="group-heading">Your groups</h3>
                  <div className="group-room-list">
                    {rooms.map((r) => (
                      <button key={String(r.room_id)} onClick={() => setRoom(r)}>
                        <span className="room-icon">
                          <Users size={18} />
                        </span>
                        <span>{String(r.name)}</span>
                        <ChevronRight size={16} />
                      </button>
                    ))}
                  </div>
                </>
              )}
              <div className="group-heading">
                <h3>New group</h3>
                <span className="count-badge" data-full={members.length >= 2}>
                  {members.length} of 6 selected
                </span>
              </div>
              <p className="field-hint">
                Choose 2–6 bots. Each brings its own tools and instructions.
              </p>
              {caps.driver !== true && (
                <p className="callout" role="note">
                  <TriangleAlert size={17} />
                  <span>
                    Hermes must have its hosted-room driver running before agents can respond.
                  </span>
                </p>
              )}
              <label>
                Group name
                <input
                  placeholder="e.g. Research team"
                  maxLength={120}
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                />
              </label>
              <div className="group-members">
                {profiles
                  .filter(
                    (p) =>
                      !Array.isArray(caps.seatable_profiles) ||
                      (caps.seatable_profiles as string[]).includes(p.id),
                  )
                  .map((p) => (
                    <label className={members.includes(p.id) ? 'selected' : ''} key={p.id}>
                      <input
                        type="checkbox"
                        checked={members.includes(p.id)}
                        disabled={members.length >= 6 && !members.includes(p.id)}
                        onChange={(e) =>
                          setMembers(
                            e.target.checked
                              ? [...members, p.id]
                              : members.filter((id) => id !== p.id),
                          )
                        }
                      />
                      <BotAvatar id={p.id} appearance={p.appearance} small />
                      <span>{p.name}</span>
                      {members.includes(p.id) && <Check size={17} />}
                    </label>
                  ))}
              </div>
              <button
                className="button button-primary"
                disabled={busy || !api || !name.trim() || members.length < 2 || members.length > 6}
                onClick={() => void create()}
              >
                Create group
              </button>
            </>
          ) : (
            <>
              <button onClick={() => setRoom(undefined)}>← All groups</button>
              <button
                className="button button-ghost"
                onClick={async () => {
                  if (!confirm('Disband this group and stop its work?')) return;
                  try {
                    await api?.write('group.disband', profile, { room_id: room.room_id });
                    setRooms((rows) => rows.filter((r) => r.room_id !== room.room_id));
                    setRoom(undefined);
                  } catch (e) {
                    setError(String(e));
                  }
                }}
              >
                Disband group
              </button>
              {driver.last_error ? <p role="alert">{String(driver.last_error)}</p> : null}
              {driver.working ? (
                <p className="bot-working">
                  Agents are working
                  <span className="thinking-dots">
                    <i />
                    <i />
                    <i />
                  </span>
                </p>
              ) : null}
              {(Array.isArray(driver.pending_actions) ? (driver.pending_actions as Row[]) : [])
                .filter((a) => a.kind === 'approval')
                .map((a, i) => (
                  <div className="approval-card" key={i}>
                    <p>{String(a.description ?? a.command ?? 'A group agent needs approval')}</p>
                    {['deny', 'once'].map((choice) => (
                      <button
                        className="button"
                        key={choice}
                        onClick={() =>
                          void api
                            ?.write('group.approve', profile, {
                              room_id: room.room_id,
                              member_id: a.member_id,
                              task_id: a.task_id,
                              execution_generation: a.execution_generation,
                              request_id: crypto.randomUUID(),
                              choice,
                            })
                            .catch((e) => setError(String(e)))
                        }
                      >
                        {choice === 'deny' ? 'Deny' : 'Allow once'}
                      </button>
                    ))}
                  </div>
                ))}
              <div className="group-events">
                {events.map((e) => {
                  const payload = e.payload as Row;
                  const actor = e.actor as Row;
                  return (
                    <article key={String(e.event_id)} className="group-event">
                      <strong>
                        {String(
                          actor?.display_name ??
                            actor?.profile ??
                            (e.kind === 'message.user' ? 'You' : 'Group activity'),
                        )}
                      </strong>
                      {typeof payload?.text === 'string' && payload.text.length > 0 ? (
                        <>
                          <Suspense fallback={<p>{visibleMessage(String(payload.text))}</p>}>
                            <Markdown text={visibleMessage(String(payload.text))} />
                          </Suspense>
                          <Artifacts
                            text={String(payload.text)}
                            profileOverride={
                              typeof actor?.profile === 'string' ? actor.profile : profile
                            }
                          />
                        </>
                      ) : (
                        <p>{String(e.kind).replaceAll('.', ' ')}</p>
                      )}
                    </article>
                  );
                })}
              </div>
              <form
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (!api || busy || !text.trim()) return;
                  setBusy(true);
                  setError('');
                  try {
                    await api.write('group.send', profile, {
                      room_id: room.room_id,
                      event_id: crypto.randomUUID(),
                      payload: { text, thread_id: crypto.randomUUID() },
                    });
                    setText('');
                  } catch (e) {
                    setError(String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                <textarea
                  aria-label="Message group"
                  value={text}
                  onChange={(e) => setText(e.target.value)}
                />
                <button className="button" disabled={busy || !text.trim()}>
                  Send to group
                </button>
                <button
                  className="button"
                  type="button"
                  onClick={() =>
                    void api
                      ?.write('group.stop', profile, {
                        room_id: room.room_id,
                        cancel_id: crypto.randomUUID(),
                      })
                      .catch((e) => setError(String(e)))
                  }
                >
                  <Square size={15} />
                  Stop group
                </button>
              </form>
            </>
          )}
        </div>
      </WorkspaceDialog>
    </>
  );
}
