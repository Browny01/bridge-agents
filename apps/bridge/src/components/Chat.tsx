import { useShallow } from 'zustand/react/shallow';
import { lazy, Suspense, memo, useMemo, useEffect, useRef, useState, type FormEvent } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  Clipboard,
  FileText,
  LoaderCircle,
  Paperclip,
  Plus,
  Mic,
  SlidersHorizontal,
  ShieldCheck,
  Square,
  CircleCheck,
  X,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import type { AgentMessage, Approval } from '@bridge/core';
import { useBridge } from '../lib/store';
import { normalizeMessages } from '@bridge/hermes';
import { Interactions } from './Interactions';
import { ModelPicker } from './ModelPicker';
import { Artifacts, visibleMessage, AttachmentPreview } from './Artifacts';
import { usePreferences } from '../lib/preferences';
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
const Message = memo(function Message({ message }: { message: AgentMessage }) {
  return message.role === 'tool' ? (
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
    </details>
  ) : (
    <article className={`message message-${message.role}`}>
      <div className="message-content">
        {message.role === 'user' && (
          <div className="user-attachments">
            {message.attachments?.map((a, i) =>
              a.url ? (
                <AttachmentPreview key={i} url={a.url} name={a.name} />
              ) : (
                <span className="file-card" key={i}>
                  <FileText size={22} />
                  {a.name}
                </span>
              ),
            )}
          </div>
        )}
        {message.role === 'user' && !message.attachments?.length && (
          <Artifacts text={message.content} />
        )}
        <Markdown
          text={(message.role === 'assistant'
            ? visibleMessage(message.content)
            : message.content
          ).replace(/\[Attachment: [^\]]+\]/g, '')}
        />
        {message.role === 'assistant' && <Artifacts text={message.content} />}
      </div>
      {message.role === 'assistant' && (
        <div className="message-actions">
          <IconButton
            label="Copy response"
            onClick={() => void navigator.clipboard.writeText(message.content).catch(() => {})}
          >
            <Clipboard size={14} />
          </IconButton>
        </div>
      )}
    </article>
  );
});
function ApprovalCard({ approval }: { approval: Approval }) {
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const provider = useBridge((s) => s.provider);
  const profile = useBridge((s) => s.profile);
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
    <div className="approval">
      <div>
        <ShieldCheck size={18} />
        <strong>Permission needed</strong>
      </div>
      <p>{approval.description}</p>
      {approval.command && <pre>{approval.command}</pre>}
      <div>
        {approval.choices.map((choice) => (
          <Button
            key={choice}
            disabled={busy}
            variant={choice === 'deny' ? 'secondary' : 'primary'}
            onClick={() => void answer(choice)}
          >
            {(
              {
                once: 'Allow once',
                session: 'Allow for session',
                always: 'Always allow',
                deny: 'Deny',
              } as Record<string, string>
            )[choice] ?? choice}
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
          (prefs.showToolActivity || m.role !== 'tool') &&
          (prefs.streaming || !conversation?.running || !m.id.startsWith('stream-')),
      ),
    [conversation?.messages, conversation?.running, prefs.showToolActivity, prefs.streaming],
  );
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
    if (stick.current && rows.length) {
      const frame = requestAnimationFrame(() => {
        if (stick.current && !document.querySelector('[role="dialog"]'))
          parent.current?.scrollTo({ top: parent.current.scrollHeight, behavior: 'instant' });
      });
      return () => cancelAnimationFrame(frame);
    }
  }, [rows, totalSize]);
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
                  style={{ transform: `translateY(${item.start}px)` }}
                >
                  <Message message={rows[item.index]} />
                </div>
              ))}
            </div>
          </>
        ) : (
          <div className="welcome">
            {connected ? <BotAvatar id={s.profile} /> : <BridgeMark />}
            <h1>
              {connected
                ? (s.profiles.find((p) => p.id === s.profile)?.name ?? 'Your bot')
                : 'Welcome to Bridge'}
            </h1>
            <p>{connected ? 'Start a conversation.' : 'Connect your bots to get started.'}</p>
            {!connected && (
              <Button variant="primary" onClick={() => useBridge.setState({ settings: true })}>
                Connect your first bot
              </Button>
            )}
          </div>
        )}
      </div>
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
      <div className="chat-bottom">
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
        {conversation?.running && (
          <div className="bot-working" role="status" aria-live="polite">
            <BotAvatar id={bot?.id ?? s.profile} appearance={bot?.appearance} small />
            <span>
              {bot?.name ?? 'Your bot'} is working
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
        <Composer key={`${s.connectionId}:${s.profile}`} running={conversation?.running ?? false} />
      </div>
    </section>
  );
}
function FilePreview({ file }: { file: File }) {
  const [url, setUrl] = useState('');
  useEffect(() => {
    if (!/^image\/(png|jpeg|gif|webp)$/.test(file.type)) return;
    const url = URL.createObjectURL(file);
    setUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [file]);
  return url ? <AttachmentPreview url={url} name={file.name} /> : <FileText size={20} />;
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
    window.addEventListener('bridge:compose', compose);
    return () => window.removeEventListener('bridge:compose', compose);
  }, []);
  async function submit(e?: FormEvent) {
    e?.preventDefault();
    if ((!text.trim() && !files.length) || s.busy || running) return;
    setError('');
    try {
      await s.send(text.trim(), files, model || undefined, modelProvider || undefined, {
        reasoning,
        serviceTier,
      });
      setText('');
      if (ref.current) ref.current.style.height = 'auto';
      setFiles([]);
    } catch (e) {
      setError(String(e));
    }
  }
  return (
    <>
      <form className="composer" onSubmit={(e) => void submit(e)}>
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
        {files.length > 0 && (
          <div className="attachment-list">
            {files.map((file, i) => (
              <span key={`${file.name}-${i}`}>
                <FilePreview file={file} />
                {file.name}
                <button
                  type="button"
                  aria-label={`Remove ${file.name}`}
                  onClick={() => setFiles(files.filter((_, index) => index !== i))}
                >
                  <X size={13} />
                </button>
              </span>
            ))}
          </div>
        )}
        <div className="composer-row">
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
                <Dropdown.Item
                  disabled={
                    !connected || !s.provider?.capabilities.attachments || running || s.busy
                  }
                  onSelect={() => input.current?.click()}
                >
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
            onChange={(e) => {
              const selected = Array.from(e.target.files ?? []);
              if (selected.some((f) => f.size > 10 * 1024 * 1024))
                setError('Each attachment must be smaller than 10 MB.');
              else setFiles([...files, ...selected].slice(0, 8));
              e.target.value = '';
            }}
          />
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
            placeholder={`Message ${s.profiles.find((p) => p.id === s.profile)?.name ?? 'your bot'}`}
            rows={1}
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
          {running ? (
            <IconButton
              className="send-button"
              label="Stop response"
              onClick={() => void s.cancel().catch((e) => setError(String(e)))}
            >
              <Square size={16} />
            </IconButton>
          ) : text.trim() || files.length ? (
            <Button
              type="submit"
              className="send-button"
              aria-label="Send message"
              disabled={!connected || s.busy}
            >
              <ArrowUp size={21} />
            </Button>
          ) : (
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
          )}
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
