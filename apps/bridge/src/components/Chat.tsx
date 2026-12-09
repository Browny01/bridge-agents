import { useShallow } from 'zustand/react/shallow';
import {
  lazy,
  Suspense,
  memo,
  useMemo,
  useEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type FormEvent,
} from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  Check,
  Clipboard,
  Reply,
  FileText,
  ImagePlus,
  LoaderCircle,
  Paperclip,
  Plus,
  Mic,
  SlidersHorizontal,
  ShieldCheck,
  Send,
  Hand,
  Monitor,
  Undo2,
  Square,
  Users,
  CircleCheck,
  X,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import type { AgentMessage, Approval, UsageSummary } from '@bridge/core';
import { useBridge } from '../lib/store';
import { stripAskRequests, peerReplyParts, visiblePeerText } from '@bridge/agents';
import { usePeers } from '../lib/peers';
import { normalizeMessages } from '@bridge/hermes';
import { Interactions } from './Interactions';
import { ModelPicker } from './ModelPicker';
import { Artifacts, visibleMessage, AttachmentPreview, formatSize, StoredFile } from './Artifacts';
import { usePreferences } from '../lib/preferences';
import { GenUi } from './GenUi';
import { BridgeMark, BotAvatar } from './Brand';
const EMPTY_MESSAGES: AgentMessage[] = [];
const LazyMarkdown = lazy(() => import('./Markdown'));
const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <Suspense fallback={<p>{text}</p>}>
      <LazyMarkdown text={text} />
    </Suspense>
  );
});
function CopyButton({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <IconButton
      label={copied ? 'Copied' : label}
      data-copied={copied}
      onClick={() =>
        void navigator.clipboard
          .writeText(text)
          .then(() => setCopied(true))
          .catch(() => {})
      }
    >
      {copied ? <Check size={14} /> : <Clipboard size={14} />}
    </IconButton>
  );
}
/** Hide transport markers such as "[Image attached at: /path] [screenshot]" from the transcript. */
function cleanText(text: string) {
  return text
    .replace(/\[(?:Image|File|Document)s? attached at:[^\]]*\](?:[ \t]*\[[^\]]*\])?/gi, '')
    .replace(/\[Attachment: [^\]]+\]/g, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}
const Message = memo(function Message({
  message,
  fresh,
}: {
  message: AgentMessage;
  fresh?: boolean;
}) {
  // Paths in a reply become download cards only where the platform can read them back.
  const paths = useBridge((s) => !!s.provider?.readArtifact);
  const sessionId = useBridge((s) => s.activeId);
  const peerReply = message.role === 'user' ? peerReplyParts(message.content) : undefined;
  const text = cleanText(
    message.role === 'assistant'
      ? stripAskRequests(paths ? visibleMessage(message.content) : message.content)
      : visiblePeerText(message.content),
  );
  if (peerReply)
    return (
      <article className="message message-peer">
        <div className="peer-reply">
          {peerReply.map((part, i) => (
            <details key={i} open={peerReply.length === 1 && part.text.length < 600}>
              <summary>
                <Users size={14} />
                <span>{part.agent} answered</span>
                <ChevronDown size={13} />
              </summary>
              <Markdown text={part.text} />
            </details>
          ))}
        </div>
      </article>
    );
  return message.role === 'tool' ? (
    <>
      <details className="tool-result">
        <summary>
          {message.tool?.status === 'running' ? (
            <LoaderCircle size={14} className="spin" />
          ) : (
            <CircleCheck size={16} />
          )}
          <span>{(message.tool?.name ?? 'Tool result').replaceAll('_', ' ')}</span>
          <span className={`tool-state ${message.tool?.status === 'running' ? 'running' : ''}`}>
            {message.tool?.status === 'running' ? 'Running' : 'Completed'}
          </span>
          <ChevronDown size={13} />
        </summary>
        <div className="tool-detail-heading">Execution details</div>
        <pre>{message.tool?.detail ?? message.content}</pre>
        {message.tool?.images?.map((h) => (
          <StepImage key={h} handle={h} />
        ))}
      </details>
      {!!message.tool?.undoFiles && (
        <UndoFiles toolId={message.tool.id} files={message.tool.undoFiles} />
      )}
    </>
  ) : (
    // Focusable so a tap shows this message's actions on touch screens.
    <article
      tabIndex={-1}
      className={`message message-${message.role} ${fresh ? 'message-new' : ''}`}
    >
      <div className="message-content">
        {message.role === 'user' && (
          <div className="user-attachments">
            {message.attachments?.map((a, i) =>
              a.url ? (
                <AttachmentPreview key={i} url={a.url} name={a.name} />
              ) : a.handle ? (
                <StoredFile key={i} file={a} compact />
              ) : (
                <span className="file-chip" key={i}>
                  <FileText size={18} />
                  <span>{a.name}</span>
                </span>
              ),
            )}
          </div>
        )}
        {paths && message.role === 'user' && !message.attachments?.length && (
          <Artifacts text={message.content} />
        )}
        {text && <Markdown text={text} />}
        {paths && message.role === 'assistant' && <Artifacts text={message.content} />}
        {message.role === 'assistant' && !!message.ui?.length && (
          <GenUi blocks={message.ui} sessionId={sessionId} />
        )}
        {message.role === 'assistant' && !!message.attachments?.length && (
          <div className="artifacts">
            {message.attachments.map((a, i) => (
              <StoredFile key={a.handle ?? i} file={a} />
            ))}
          </div>
        )}
      </div>
      <div className="message-actions">
        <CopyButton
          text={text}
          label={message.role === 'user' ? 'Copy message' : 'Copy response'}
        />
        {message.role === 'assistant' && (
          <IconButton
            label="Reply to response"
            onClick={() => window.dispatchEvent(new CustomEvent('bridge:reply', { detail: text }))}
          >
            <Reply size={14} />
          </IconButton>
        )}
      </div>
    </article>
  );
});
function PeerStrip() {
  const notes = usePeers((p) => p.notes);
  const answer = usePeers((p) => p.answer);
  const active = useBridge((s) => s.activeId);
  const mine = notes.filter((n) => n.sessionId === active);
  if (!mine.length) return null;
  return (
    <div className="peer-strip" role="status" aria-live="polite">
      {mine.map((n) => (
        <div className="peer-note" key={n.id}>
          <Users size={15} />
          <span>
            <strong>{n.from}</strong> {n.status === 'waiting' ? 'wants to ask' : 'is asking'}{' '}
            <strong>{n.to}</strong>
            <small>{n.task}</small>
          </span>
          {n.status === 'waiting' ? (
            <>
              <Button variant="primary" onClick={() => answer(n.id, true)}>
                Allow
              </Button>
              <Button variant="ghost" onClick={() => answer(n.id, false)}>
                Decline
              </Button>
            </>
          ) : (
            <LoaderCircle size={14} className="spin" />
          )}
        </div>
      ))}
    </div>
  );
}
/** A screenshot a step took (the browser's visual fallback), loaded when the step is opened. */
function StepImage({ handle }: { handle: string }) {
  const provider = useBridge((s) => s.provider);
  const [src, setSrc] = useState('');
  useEffect(() => {
    let live = true;
    provider?.image?.(handle).then(
      (u) => live && setSrc(u),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [provider, handle]);
  return src ? <img className="step-image" src={src} alt="What the agent saw" /> : null;
}
function money(n: number) {
  return n > 0 && n < 0.01 ? '<$0.01' : `$${n.toFixed(2)}`;
}
function tokenCount(n: number) {
  return n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : String(n);
}
/** Spend today and in this conversation, and what the next step will roughly cost. */
function BudgetChip({ running }: { running: boolean }) {
  const provider = useBridge((s) => s.provider);
  const sessionId = useBridge((s) => s.activeId);
  const [usage, setUsage] = useState<UsageSummary | null>(null);
  useEffect(() => {
    if (!provider?.usage || running) return;
    let live = true;
    provider.usage(sessionId).then(
      (u) => live && setUsage(u),
      () => live && setUsage(null),
    );
    return () => {
      live = false;
    };
  }, [provider, sessionId, running]);
  if (!provider?.usage || !usage) return null;
  const priced = usage.next?.priced ?? usage.today.cost > 0;
  const amount = (cost: number, tokens: number) =>
    priced ? money(cost) : `${tokenCount(tokens)} tokens`;
  const parts = [
    `${amount(usage.today.cost, usage.today.tokens)}${
      priced && usage.dailyCap ? ` of ${money(usage.dailyCap)}` : ''
    } today`,
  ];
  if (usage.conversation?.calls)
    parts.push(`${amount(usage.conversation.cost, usage.conversation.tokens)} this conversation`);
  if (usage.next) parts.push(`next step ≈ ${amount(usage.next.cost, usage.next.tokens)}`);
  if (usage.route) {
    const model = usage.route.model.split('/').slice(1).join('/') || usage.route.model;
    parts.push(`${model}${usage.route.effort ? ` (${usage.route.effort})` : ''}`);
  }
  const near = !!usage.dailyCap && usage.today.cost >= usage.dailyCap * 0.8;
  return (
    <p
      className={`budget-chip ${near ? 'near-cap' : ''}`}
      title={[
        usage.dailyCap
          ? `Daily cap ${money(usage.dailyCap)}${usage.turnCap ? `, ${money(usage.turnCap)} per request` : ''}. Set in runtime.toml under [limits].`
          : 'No daily cap set. Add one in runtime.toml under [limits].',
        usage.route ? `Model choice: ${usage.route.text}` : '',
      ]
        .filter(Boolean)
        .join('\n')}
    >
      {parts.join(' · ')}
    </p>
  );
}
function UndoFiles({ toolId, files }: { toolId: string; files: number }) {
  const provider = useBridge((s) => s.provider);
  const sessionId = useBridge((s) => s.activeId);
  const [state, setState] = useState<'idle' | 'busy' | 'done'>('idle');
  const [error, setError] = useState('');
  if (!provider?.undoStep || !sessionId) return null;
  const restore = provider.undoStep.bind(provider);
  return (
    <div className="tool-undo">
      <Button
        variant="secondary"
        disabled={state !== 'idle'}
        onClick={() => {
          setState('busy');
          setError('');
          restore(sessionId, toolId).then(
            () => setState('done'),
            (e: unknown) => {
              setError(e instanceof Error ? e.message : String(e));
              setState('idle');
            },
          );
        }}
      >
        <Undo2 size={14} />
        {state === 'done'
          ? 'Files restored'
          : `Undo file changes (${files} file${files === 1 ? '' : 's'})`}
      </Button>
      {error && <span role="alert">{error}</span>}
    </div>
  );
}
function useCountdown(until?: number) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!until) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [until]);
  return until ? Math.max(0, Math.ceil((until - now) / 1000)) : undefined;
}
const CHOICE_LABELS: Record<string, string> = {
  once: 'Allow once',
  session: 'Allow for this conversation',
  always: 'Always allow',
  deny: 'Deny',
  send: 'Send now',
  done: "I'm done",
  cancel: 'Cancel',
  undo: 'Undo',
};
function ApprovalCard({ approval }: { approval: Approval }) {
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const provider = useBridge((s) => s.provider);
  const profile = useBridge((s) => s.profile);
  const sending = approval.kind === 'send';
  const left = useCountdown(sending ? approval.expiresAt : undefined);
  async function answer(choice: string) {
    setBusy(true);
    try {
      await provider?.approve(approval, profile, choice);
      useBridge.setState((s) => {
        const c = s.conversations[approval.sessionId];
        return c
          ? {
              conversations: {
                ...s.conversations,
                [approval.sessionId]: {
                  ...c,
                  approvals: c.approvals.filter((a) => a.id !== approval.id),
                },
              },
            }
          : {};
      });
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className={`approval ${sending ? 'approval-send' : ''}`}>
      <div>
        {sending ? (
          <Send size={17} />
        ) : approval.kind === 'takeover' ? (
          <Hand size={17} />
        ) : (
          <ShieldCheck size={18} />
        )}
        <strong>
          {approval.kind === 'takeover'
            ? 'Your turn'
            : sending
              ? left === undefined
                ? 'Sending soon'
                : left > 0
                  ? `Sending in ${left}s`
                  : 'Sending…'
              : 'Permission needed'}
        </strong>
      </div>
      <p>{approval.description}</p>
      {approval.reason && <p className="approval-reason">{approval.reason}</p>}
      {approval.command && <pre>{approval.command}</pre>}
      {approval.preview && <pre className="approval-preview">{approval.preview}</pre>}
      <div>
        {approval.kind === 'takeover' && approval.effect === 'desktop' && (
          <Button
            variant="secondary"
            onClick={() => window.dispatchEvent(new CustomEvent('bridge:open-computer'))}
          >
            <Monitor size={15} /> Open screen
          </Button>
        )}
        {approval.choices.map((choice) => (
          <Button
            key={choice}
            disabled={busy}
            variant={['deny', 'undo', 'cancel'].includes(choice) ? 'secondary' : 'primary'}
            onClick={() => void answer(choice)}
          >
            {CHOICE_LABELS[choice] ?? choice}
          </Button>
        ))}
      </div>
      {error && <p role="alert">{error}</p>}
    </div>
  );
}
export function Chat() {
  const s = useBridge(
    useShallow(({ conversations, ...rest }) => {
      void conversations;
      return rest;
    }),
  );
  const prefs = usePreferences();
  const bot = s.profiles.find((p) => p.id === s.profile);
  const conversation = useBridge((state) =>
    state.activeId ? state.conversations[state.activeId] : undefined,
  );
  const rows = useMemo(
    () =>
      (conversation?.messages ?? EMPTY_MESSAGES).filter(
        (m) =>
          (prefs.showToolActivity ||
            m.role !== 'tool' ||
            !!m.tool?.undoFiles ||
            !!m.tool?.notice ||
            !!m.tool?.images?.length) &&
          (prefs.streaming || !conversation?.running || !m.id.startsWith('stream-')),
      ),
    [conversation?.messages, conversation?.running, prefs.showToolActivity, prefs.streaming],
  );
  // Only messages that arrive after a conversation is open animate in; loads and scrolling don't.
  const [seen, setSeen] = useState<{ key?: string; ids: Set<string>; fresh: Set<string> }>({
    ids: new Set(),
    fresh: new Set(),
  });
  if (seen.key !== s.activeId) {
    setSeen({ key: s.activeId, ids: new Set(rows.map((m) => m.id)), fresh: new Set() });
  } else {
    const added = rows.filter((m) => !seen.ids.has(m.id)).map((m) => m.id);
    if (added.length)
      setSeen({
        key: seen.key,
        ids: new Set([...seen.ids, ...added]),
        fresh: added.length <= 3 && seen.ids.size ? new Set([...seen.fresh, ...added]) : seen.fresh,
      });
  }
  const [historyCursor, setHistoryCursor] = useState<string>(),
    [historyLoaded, setHistoryLoaded] = useState(false),
    [historyBusy, setHistoryBusy] = useState(false);
  useEffect(() => {
    setHistoryLoaded(false);
    setHistoryCursor(undefined);
  }, [s.activeId]);
  async function older() {
    if (!s.provider?.management || !s.activeId || historyBusy) return;
    setHistoryBusy(true);
    const id = s.activeId;
    try {
      const page = await s.provider.management.read('transcript', s.profile, {
        session_id: id,
        order: 'latest',
        limit: 100,
        inline_images: true,
        ...(historyCursor ? { cursor: historyCursor } : {}),
      });
      if (useBridge.getState().activeId !== id) return;
      if (page.reset && historyCursor)
        throw Error(
          'Hermes changed the stored transcript. Reopen this conversation before loading older messages.',
        );
      const rows = normalizeMessages((page.rows as unknown[]) ?? []);
      useBridge.setState((state) => {
        const c = state.conversations[id];
        const all = new Map([...rows, ...c.messages].map((m) => [m.id, m]));
        return {
          conversations: { ...state.conversations, [id]: { ...c, messages: [...all.values()] } },
        };
      });
      setHistoryLoaded(true);
      setHistoryCursor(typeof page.next_cursor === 'string' ? page.next_cursor : undefined);
    } catch (e) {
      useBridge.setState({ error: String(e) });
    } finally {
      setHistoryBusy(false);
    }
  }
  const parent = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const [away, setAway] = useState(false);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parent.current,
    estimateSize: (i) => Math.min(500, 70 + (rows[i]?.content.length ?? 0) / 2),
    overscan: 4,
    getItemKey: (i) => rows[i]?.id ?? i,
  });
  virtualizer.shouldAdjustScrollPositionOnItemSizeChange = (item, _delta, instance) =>
    !stick.current && item.end < (instance.scrollOffset ?? 0);
  const totalSize = virtualizer.getTotalSize();
  useEffect(() => {
    if (stick.current && rows.length && prefs.autoScroll) {
      const frame = requestAnimationFrame(() => {
        if (stick.current && !document.querySelector('[role="dialog"]'))
          parent.current?.scrollTo({ top: parent.current.scrollHeight, behavior: 'instant' });
      });
      return () => cancelAnimationFrame(frame);
    }
  }, [rows, totalSize, prefs.autoScroll]);
  useEffect(() => {
    stick.current = true;
    setAway(false);
  }, [s.activeId]);
  const connected = s.status === 'connected';
  const startedAt = s.sessions.find((session) => session.id === s.activeId)?.startedAt;
  return (
    <section
      className={`chat-workspace ${prefs.compactTools ? 'compact-tools' : ''}`}
      aria-label="Conversation"
    >
      <div
        ref={parent}
        className="conversation-scroll"
        onWheel={(event) => {
          if (event.deltaY < 0) {
            stick.current = false;
            setAway(true);
          }
        }}
        onTouchMove={() => {
          stick.current = false;
          setAway(true);
        }}
        onKeyDown={(event) => {
          if (['ArrowUp', 'PageUp', 'Home'].includes(event.key)) {
            stick.current = false;
            setAway(true);
          }
        }}
        onScroll={() => {
          const el = parent.current;
          if (el) {
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 2;
            setAway(!stick.current);
          }
        }}
      >
        {rows.length ? (
          <>
            {(!historyLoaded || historyCursor) && (
              <Button variant="ghost" disabled={historyBusy} onClick={() => void older()}>
                Load older messages
              </Button>
            )}
            {!!startedAt && (
              <p className="chat-date">
                {new Date(startedAt * 1000).toLocaleString([], {
                  month: 'short',
                  day: 'numeric',
                  hour: 'numeric',
                  minute: '2-digit',
                })}
              </p>
            )}
            <div className="transcript" style={{ height: virtualizer.getTotalSize() }}>
              {virtualizer.getVirtualItems().map((item) => (
                <div
                  key={item.key}
                  data-index={item.index}
                  ref={virtualizer.measureElement}
                  className="virtual-message"
                  data-last={item.index === rows.length - 1 || undefined}
                  data-grouped={
                    (item.index > 0 &&
                      rows[item.index - 1].role === rows[item.index].role &&
                      rows[item.index].role !== 'tool') ||
                    undefined
                  }
                  style={{ transform: `translateY(${item.start}px)` }}
                >
                  <Message message={rows[item.index]} fresh={seen.fresh.has(rows[item.index].id)} />
                </div>
              ))}
            </div>
          </>
        ) : (
          <div className="welcome">
            {connected ? (
              <BotAvatar
                id={s.profile}
                appearance={s.profiles.find((p) => p.id === s.profile)?.appearance}
              />
            ) : (
              <BridgeMark />
            )}
            <h1>
              {connected
                ? (s.profiles.find((p) => p.id === s.profile)?.name ?? 'Your agent')
                : 'Welcome to Bridge'}
            </h1>
            <p>{connected ? 'Start a conversation.' : 'Connect your agents to get started.'}</p>
            {!connected && (
              <Button
                variant="primary"
                onClick={() =>
                  useBridge.setState({
                    settings: true,
                    settingsSection: 'connections',
                    settingsList: false,
                  })
                }
              >
                Connect your first agent
              </Button>
            )}
            {connected && prefs.starterPrompts && (
              <div className="starter-prompts" aria-label="Suggested prompts">
                {[
                  'What can you help me with?',
                  'Summarize what you did recently',
                  'Help me plan my week',
                  'Explain something to me simply',
                ].map((prompt) => (
                  <button
                    key={prompt}
                    onClick={() =>
                      window.dispatchEvent(new CustomEvent('bridge:compose', { detail: prompt }))
                    }
                  >
                    {prompt}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
      <div className="chat-bottom">
        {away && (
          <IconButton
            className="jump-bottom"
            label="Scroll to latest message"
            onClick={() => {
              stick.current = true;
              parent.current?.scrollTo({ top: parent.current.scrollHeight, behavior: 'smooth' });
              setAway(false);
            }}
          >
            <ArrowDown size={16} />
          </IconButton>
        )}
        <Interactions />
        {conversation?.approvals.map((a) => (
          <ApprovalCard key={a.id} approval={a} />
        ))}
        {conversation?.error && (
          <div role="alert" className="notice error">
            {conversation.error}
          </div>
        )}
        {s.busy && !conversation?.running && (
          <p className="working">
            <LoaderCircle size={13} className="spin" /> Loading conversation…
          </p>
        )}
        <PeerStrip />
        {conversation?.running && (
          <div className="bot-working" role="status" aria-live="polite">
            <BotAvatar id={bot?.id ?? s.profile} appearance={bot?.appearance} small />
            <span>
              {bot?.name ?? 'Your agent'} is working
              <span className="thinking-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
            </span>
            <IconButton
              label="Stop response"
              onClick={() => void s.cancel().catch((e) => useBridge.setState({ error: String(e) }))}
            >
              <Square size={11} />
            </IconButton>
          </div>
        )}
        <BudgetChip running={conversation?.running ?? false} />
        <Composer key={`${s.connectionId}:${s.profile}`} running={conversation?.running ?? false} />
      </div>
    </section>
  );
}
function useThumbnail(file: File) {
  const [url, setUrl] = useState('');
  useEffect(() => {
    if (!/^image\/(png|jpeg|gif|webp)$/.test(file.type)) return;
    let live = true;
    let made = '';
    void (async () => {
      try {
        // A 192px copy keeps the composer instant even with 12 MP photos.
        const bitmap = await createImageBitmap(file, { resizeWidth: 192, resizeQuality: 'medium' });
        const canvas = document.createElement('canvas');
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        canvas.getContext('2d')?.drawImage(bitmap, 0, 0);
        bitmap.close();
        const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, 'image/jpeg', 0.82));
        made = URL.createObjectURL(blob ?? file);
      } catch {
        made = URL.createObjectURL(file);
      }
      if (live) setUrl(made);
      else URL.revokeObjectURL(made);
    })();
    return () => {
      live = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [file]);
  return url;
}
function AttachmentItem({
  file,
  uploading,
  onRemove,
}: {
  file: File;
  uploading: boolean;
  onRemove: () => void;
}) {
  const thumb = useThumbnail(file);
  const image = file.type.startsWith('image/');
  const ext = file.name.split('.').at(-1)?.toUpperCase().slice(0, 4) ?? 'FILE';
  return (
    <li className={`attachment-item ${image ? 'is-image' : 'is-file'}`} data-uploading={uploading}>
      {image ? (
        thumb ? (
          <img src={thumb} alt={file.name} decoding="async" />
        ) : (
          <span className="attachment-shimmer" />
        )
      ) : (
        <>
          <span className="attachment-ext">
            <FileText size={18} />
            <small>{ext}</small>
          </span>
          <span className="attachment-meta">
            <strong>{file.name}</strong>
            <small>{formatSize(file.size)}</small>
          </span>
        </>
      )}
      {uploading && (
        <span className="attachment-progress" role="status" aria-label={`Uploading ${file.name}`}>
          <LoaderCircle size={16} className="spin" />
        </span>
      )}
      <button
        type="button"
        className="attachment-remove"
        aria-label={`Remove ${file.name}`}
        disabled={uploading}
        onClick={onRemove}
      >
        <X size={12} strokeWidth={2.5} />
      </button>
    </li>
  );
}
function Composer({ running }: { running: boolean }) {
  const s = useBridge(
    useShallow((state) => {
      const { conversations, ...rest } = state;
      void conversations;
      return rest;
    }),
  );
  const [slashCommands, setSlashCommands] = useState<string[][]>([]),
    [slashIndex, setSlashIndex] = useState(0);
  const [text, setText] = useState('');
  const [files, setFiles] = useState<File[]>([]);
  const [error, setError] = useState('');
  const [model, setModel] = useState('');
  const [modelProvider, setModelProvider] = useState('');
  const [reasoning, setReasoning] = useState(''),
    [serviceTier, setServiceTier] = useState('');
  const [modelOpen, setModelOpen] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const connected = s.status === 'connected';
  const [dragging, setDragging] = useState(false);
  const [quote, setQuote] = useState('');
  const canSteer = !!s.provider?.capabilities.steering;
  const canAttach = connected && !!s.provider?.capabilities.attachments && !running && !s.busy;
  function addFiles(selected: File[]) {
    if (!selected.length || !canAttach) return;
    if (selected.some((f) => f.size > 10 * 1024 * 1024))
      setError('Each attachment must be smaller than 10 MB.');
    else {
      setError('');
      setFiles((current) => [...current, ...selected].slice(0, 8));
    }
  }
  function onDrop(e: DragEvent) {
    e.preventDefault();
    setDragging(false);
    addFiles(Array.from(e.dataTransfer.files));
  }
  function onPaste(e: ClipboardEvent) {
    const pasted = Array.from(e.clipboardData.files);
    if (!pasted.length) return;
    e.preventDefault();
    addFiles(pasted);
  }
  const slashActive = /^\/[^\s]*$/.test(text);
  const slashMatches = slashActive
    ? slashCommands
        .filter(([name]) =>
          name.replace(/^\//, '').toLowerCase().startsWith(text.slice(1).toLowerCase()),
        )
        .slice(0, 4)
    : [];
  useEffect(() => {
    let current = true;
    void s.provider?.management
      ?.read('commands', s.profile, { session_id: s.activeId })
      .then((r) => {
        if (current) setSlashCommands(Array.isArray(r.pairs) ? (r.pairs as string[][]) : []);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [s.provider, s.profile, s.activeId]);
  useEffect(() => {
    function compose(e: Event) {
      setText((e as CustomEvent<string>).detail);
      ref.current?.focus();
    }
    function reply(e: Event) {
      setQuote((e as CustomEvent<string>).detail);
      ref.current?.focus();
    }
    window.addEventListener('bridge:compose', compose);
    window.addEventListener('bridge:reply', reply);
    return () => {
      window.removeEventListener('bridge:compose', compose);
      window.removeEventListener('bridge:reply', reply);
    };
  }, []);
  async function submit(e?: FormEvent) {
    e?.preventDefault();
    if ((!text.trim() && !files.length) || !connected || s.busy || (running && !canSteer)) return;
    setError('');
    try {
      const quoted = quote
        ? `${quote
            .slice(0, 600)
            .split('\n')
            .map((line) => `> ${line}`)
            .join('\n')}\n\n`
        : '';
      await s.send(quoted + text.trim(), files, model || undefined, modelProvider || undefined, {
        reasoning,
        serviceTier,
      });
      setText('');
      setQuote('');
      if (ref.current) ref.current.style.height = 'auto';
      setFiles([]);
    } catch (e) {
      setError(String(e));
    }
  }
  return (
    <>
      <form
        className="composer"
        data-dragging={dragging}
        onSubmit={(e) => void submit(e)}
        onDragOver={(e) => {
          if (canAttach && e.dataTransfer.types.includes('Files')) {
            e.preventDefault();
            setDragging(true);
          }
        }}
        onDragLeave={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false);
        }}
        onDrop={onDrop}
      >
        {dragging && (
          <div className="drop-hint" aria-hidden="true">
            <ImagePlus size={20} /> Drop to attach
          </div>
        )}
        {slashMatches.length > 0 && (
          <div className="slash-menu" role="listbox" aria-label="Slash commands">
            {slashMatches.map(([name, description], i) => (
              <button
                type="button"
                role="option"
                aria-selected={i === slashIndex}
                key={name}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  setText(`/${name.replace(/^\//, '')} `);
                  ref.current?.focus();
                }}
              >
                <strong>/{name.replace(/^\//, '')}</strong>
                <small>{description}</small>
              </button>
            ))}
          </div>
        )}
        {quote && (
          <div className="reply-chip">
            <Reply size={14} />
            <span>{quote.replace(/\s+/g, ' ').slice(0, 140)}</span>
            <button type="button" aria-label="Cancel reply" onClick={() => setQuote('')}>
              <X size={13} />
            </button>
          </div>
        )}
        {files.length > 0 && (
          <ul className="attachment-strip" aria-label="Attachments">
            {files.map((file, i) => (
              <AttachmentItem
                key={`${file.name}-${file.size}-${i}`}
                file={file}
                uploading={s.busy}
                onRemove={() => setFiles(files.filter((_, index) => index !== i))}
              />
            ))}
          </ul>
        )}
        <div className="composer-row">
          {/* DOM order is the Tab order: message, then attach/tools, then send. */}
          <textarea
            ref={ref}
            aria-label="Message your agent"
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              setSlashIndex(0);
              e.target.style.height = 'auto';
              e.target.style.height = `${Math.min(e.target.scrollHeight, 160)}px`;
            }}
            placeholder={`Message ${s.profiles.find((p) => p.id === s.profile)?.name ?? 'your agent'}`}
            rows={1}
            enterKeyHint="send"
            autoCorrect="on"
            onPaste={onPaste}
            onKeyDown={(e) => {
              if (
                slashMatches.length &&
                ['ArrowDown', 'ArrowUp', 'Enter', 'Tab', 'Escape'].includes(e.key)
              ) {
                e.preventDefault();
                if (e.key === 'Escape') {
                  setText(text + ' ');
                  return;
                }
                if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                  setSlashIndex(
                    (i) =>
                      (i + (e.key === 'ArrowDown' ? 1 : slashMatches.length - 1)) %
                      slashMatches.length,
                  );
                  return;
                }
                setText(`/${slashMatches[slashIndex][0].replace(/^\//, '')} `);
                return;
              }

              if (
                e.key === 'Enter' &&
                !e.shiftKey &&
                !e.nativeEvent.isComposing &&
                usePreferences.getState().enterToSend
              ) {
                e.preventDefault();
                void submit();
              }
            }}
          />
          <Dropdown.Root>
            <Dropdown.Trigger asChild>
              <button type="button" className="composer-plus" aria-label="Message options">
                <Plus size={24} strokeWidth={1.5} />
              </button>
            </Dropdown.Trigger>
            <Dropdown.Portal>
              <Dropdown.Content
                className="dropdown-content"
                side="top"
                align="start"
                sideOffset={6}
              >
                <Dropdown.Item disabled={!canAttach} onSelect={() => input.current?.click()}>
                  <Paperclip size={16} />
                  Attach files or images
                </Dropdown.Item>
                <Dropdown.Item onSelect={() => setModelOpen(true)}>
                  <SlidersHorizontal size={16} />
                  Choose model
                </Dropdown.Item>
              </Dropdown.Content>
            </Dropdown.Portal>
          </Dropdown.Root>
          <input
            ref={input}
            type="file"
            multiple
            className="sr-only"
            tabIndex={-1}
            aria-hidden="true"
            onChange={(e) => {
              addFiles(Array.from(e.target.files ?? []));
              e.target.value = '';
            }}
          />
          {running && (
            <IconButton
              className="send-button"
              label="Stop response"
              onClick={() => void s.cancel().catch((e) => setError(String(e)))}
            >
              <Square size={16} />
            </IconButton>
          )}
          {(!running || canSteer) && (text.trim() || files.length) ? (
            <Button
              type="submit"
              className="send-button"
              aria-label={running ? 'Send steering message' : 'Send message'}
              disabled={!connected || s.busy}
            >
              {s.busy ? <LoaderCircle size={19} className="spin" /> : <ArrowUp size={21} />}
            </Button>
          ) : !running ? (
            <span title="Voice is not available yet">
              <button
                type="button"
                className="voice-button"
                aria-label="Voice is not available yet"
                disabled
              >
                <Mic size={21} />
              </button>
            </span>
          ) : null}
        </div>
        {modelOpen && (
          <div className="model-form">
            <p>
              Model for the next new conversation. Existing sessions keep their configured model.
            </p>
            <ModelPicker
              reasoning={reasoning}
              serviceTier={serviceTier}
              onOptionsChange={(r, t) => {
                setReasoning(r);
                setServiceTier(t);
              }}
              model={model}
              provider={modelProvider}
              onChange={(m, p) => {
                setModel(m);
                setModelProvider(p);
              }}
            />
            <Button onClick={() => setModelOpen(false)}>Done</Button>
          </div>
        )}
      </form>
      {error && (
        <div className="notice error" role="alert">
          {error}
        </div>
      )}
    </>
  );
}
