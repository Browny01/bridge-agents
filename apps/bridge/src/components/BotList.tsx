import { useState } from 'react';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import {
  Check,
  ChevronRight,
  Folder as FolderIcon,
  FolderInput,
  FolderPlus,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Trash2,
} from 'lucide-react';
import type { AgentProfile } from '@bridge/core';
import { BotAvatar } from './Brand';
import { PlatformMark } from './ProviderLogo';
import { SidebarPreview } from './SidebarPreview';
import { useFolders, type Folder } from '../lib/folders';

export type SidebarBot = AgentProfile & { gatewayId: string | undefined };
const keyOf = (bot: SidebarBot) => `${bot.gatewayId}:${bot.id}`;
const DRAG_TYPE = 'application/x-bridge-bot';

type Props = {
  bots: SidebarBot[];
  pins: string[];
  search: string;
  busy: boolean;
  showGateway: boolean;
  showPreviews: boolean;
  isSelected: (bot: SidebarBot) => boolean;
  /** Live state for a row; Bridge only tracks it for the open agent. */
  statusOf?: (bot: SidebarBot) => 'running' | 'error' | undefined;
  gatewayName: (id?: string) => string | undefined;
  /** The platform id whose logo marks agents from this connection. */
  gatewayPlatform: (id?: string) => string | undefined;
  togglePin: (bot: SidebarBot) => void;
  select: (bot: SidebarBot) => void;
  onAdd: () => void;
};

export function BotList(props: Props) {
  const { bots, pins, search, togglePin, select, isSelected } = props;
  const { folders, assign, moveBot } = useFolders();
  const [over, setOver] = useState<string>();
  const q = search.toLowerCase();
  const matches = bots.filter((b) => b.name.toLowerCase().includes(q));
  const pinned = matches.filter((b) => pins.includes(keyOf(b)));
  const rest = matches
    .filter((b) => !pins.includes(keyOf(b)))
    .toSorted((a, b) => (b.lastActive ?? 0) - (a.lastActive ?? 0));
  const inFolder = (f: Folder) => rest.filter((b) => assign[keyOf(b)] === f.id);
  const loose = rest.filter((b) => !folders.some((f) => f.id === assign[keyOf(b)]));

  const drop = (target: string | undefined) => (e: React.DragEvent) => {
    const key = e.dataTransfer.getData(DRAG_TYPE);
    setOver(undefined);
    if (!key) return;
    e.preventDefault();
    moveBot(key, target);
  };
  const dragProps = (target: string) => ({
    onDragOver: (e: React.DragEvent) => {
      if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
      e.preventDefault();
      setOver(target);
    },
    onDragLeave: (e: React.DragEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node)) setOver(undefined);
    },
    'data-over': over === target || undefined,
  });

  const row = (p: SidebarBot) => (
    <BotRow key={keyOf(p)} bot={p} {...props} folders={folders} assigned={assign[keyOf(p)]} />
  );

  return (
    <>
      {pinned.length > 0 && (
        <div className="pinned-bots">
          {pinned.map((p) => (
            <div className="pinned-tile" key={keyOf(p)}>
              <button
                className="pinned-select"
                aria-label={p.name}
                title={props.gatewayName(p.gatewayId)}
                aria-current={isSelected(p) ? 'true' : undefined}
                onClick={() => select(p)}
              >
                <BotAvatar id={p.id} appearance={p.appearance} />
                <span>{p.name}</span>
              </button>
              <button
                className="pin-bot"
                aria-label={`Unpin ${p.name}`}
                aria-pressed="true"
                onClick={() => togglePin(p)}
              >
                <PinOff size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
      {folders.map((f) => {
        const items = inFolder(f);
        // While searching, hide empty folders and keep matching ones open.
        if (q && !items.length) return null;
        const open = !f.collapsed || !!q;
        return (
          <section
            key={f.id}
            className="bot-folder"
            data-open={open}
            aria-label={`Folder ${f.name}`}
            onDrop={drop(f.id)}
            {...dragProps(f.id)}
          >
            <FolderHeader folder={f} count={items.length} open={open} />
            <div className="bot-folder-body" inert={!open}>
              <div>
                {items.map(row)}
                {!items.length && <p className="folder-empty">Drag bots here</p>}
              </div>
            </div>
          </section>
        );
      })}
      <div className="bot-loose" onDrop={drop(undefined)} {...dragProps('loose')}>
        {folders.length > 0 && loose.length > 0 && <h4 className="bot-section-label">Bots</h4>}
        {loose.map(row)}
      </div>
      {!bots.length && (
        <button className="first-bot" onClick={props.onAdd}>
          <span className="add-avatar">
            <Plus size={22} />
          </span>
          <span>Connect your first agent</span>
        </button>
      )}
      {bots.length > 0 && !matches.length && <p className="sidebar-empty">No bots found</p>}
    </>
  );
}

/** Today shows the time; anything older shows the weekday or date. */
function stamp(seconds: number) {
  const at = new Date(seconds * 1000);
  const age = Date.now() - at.getTime();
  if (at.toDateString() === new Date().toDateString())
    return at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  return age < 6 * 864e5
    ? at.toLocaleDateString([], { weekday: 'short' })
    : at.toLocaleDateString([], { month: 'short', day: 'numeric' });
}

function FolderHeader({ folder, count, open }: { folder: Folder; count: number; open: boolean }) {
  const { toggleFolder, renameFolder, removeFolder, editing, setEditing } = useFolders();
  const isEditing = editing === folder.id;
  return (
    <div className="folder-head">
      {isEditing ? (
        <form
          className="folder-rename"
          onSubmit={(e) => {
            e.preventDefault();
            renameFolder(folder.id, new FormData(e.currentTarget).get('name') as string);
          }}
        >
          <FolderIcon size={16} />
          <input
            name="name"
            aria-label="Folder name"
            defaultValue={folder.name}
            maxLength={40}
            autoFocus
            onFocus={(e) => e.currentTarget.select()}
            onBlur={(e) => renameFolder(folder.id, e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') setEditing(undefined);
            }}
          />
        </form>
      ) : (
        <>
          <button
            className="folder-toggle"
            aria-expanded={open}
            onClick={() => toggleFolder(folder.id)}
          >
            <ChevronRight size={14} className="folder-chevron" />
            <FolderIcon size={16} />
            <span>{folder.name}</span>
            <small>{count}</small>
          </button>
          <div className="folder-actions">
            <button
              className="icon-button"
              aria-label={`Rename folder ${folder.name}`}
              onClick={() => setEditing(folder.id)}
            >
              <Pencil size={13} />
            </button>
            <button
              className="icon-button"
              aria-label={`Delete folder ${folder.name}`}
              onClick={() => removeFolder(folder.id)}
            >
              <Trash2 size={13} />
            </button>
          </div>
        </>
      )}
    </div>
  );
}

function BotRow({
  bot: p,
  folders,
  assigned,
  pins,
  busy,
  showGateway,
  showPreviews,
  isSelected,
  statusOf,
  gatewayName,
  gatewayPlatform,
  togglePin,
  select,
}: Props & { bot: SidebarBot; folders: Folder[]; assigned?: string }) {
  const { moveBot, addFolder } = useFolders();
  const pinned = pins.includes(keyOf(p));
  const status = statusOf?.(p);
  return (
    <div
      className="bot-row-wrap"
      draggable
      onDragStart={(e) => {
        e.dataTransfer.setData(DRAG_TYPE, keyOf(p));
        e.dataTransfer.effectAllowed = 'move';
      }}
    >
      <button
        className={`bot-row ${isSelected(p) ? 'selected' : ''}`}
        aria-current={isSelected(p) ? 'true' : undefined}
        disabled={busy}
        onClick={() => select(p)}
      >
        <span className="bot-avatar-slot">
          <BotAvatar id={p.id} appearance={p.appearance} />
          {status && <i className="bot-status" data-status={status} title={status} />}
        </span>
        <span className="bot-copy">
          <span className="bot-line">
            <strong>{p.name}</strong>
            {!!p.lastActive && (
              <time dateTime={new Date(p.lastActive * 1000).toISOString()}>
                {stamp(p.lastActive)}
              </time>
            )}
          </span>
          {(showGateway || showPreviews) && (
            <span className="bot-preview">
              {showGateway && (
                <PlatformMark
                  platform={gatewayPlatform(p.gatewayId)}
                  label={gatewayName(p.gatewayId)}
                />
              )}
              {showPreviews && (
                <span className="bot-snippet">
                  <SidebarPreview text={p.preview || 'No messages yet'} />
                </span>
              )}
            </span>
          )}
        </span>
      </button>
      <div className="row-actions">
        <Dropdown.Root>
          <Dropdown.Trigger asChild>
            <button className="pin-bot" aria-label={`Move ${p.name} to folder`}>
              <FolderInput size={14} />
            </button>
          </Dropdown.Trigger>
          <Dropdown.Portal>
            <Dropdown.Content className="dropdown-content" align="end" sideOffset={6}>
              <Dropdown.Label className="menu-label">Move to folder</Dropdown.Label>
              {folders.map((f) => (
                <Dropdown.Item key={f.id} onSelect={() => moveBot(keyOf(p), f.id)}>
                  <FolderIcon size={16} />
                  <span className="menu-text">{f.name}</span>
                  {assigned === f.id && <Check size={15} className="menu-check" />}
                </Dropdown.Item>
              ))}
              {assigned && (
                <Dropdown.Item onSelect={() => moveBot(keyOf(p), undefined)}>
                  <Plus size={16} style={{ rotate: '45deg' }} />
                  <span className="menu-text">Remove from folder</span>
                </Dropdown.Item>
              )}
              {!!folders.length && <Dropdown.Separator className="menu-separator" />}
              <Dropdown.Item
                onSelect={() => {
                  moveBot(keyOf(p), addFolder());
                }}
              >
                <FolderPlus size={16} />
                <span className="menu-text">New folder…</span>
              </Dropdown.Item>
            </Dropdown.Content>
          </Dropdown.Portal>
        </Dropdown.Root>
        <button
          className="pin-bot"
          aria-pressed={pinned}
          aria-label={`${pinned ? 'Unpin' : 'Pin'} ${p.name}`}
          onClick={() => togglePin(p)}
        >
          {pinned ? <PinOff size={14} /> : <Pin size={14} />}
        </button>
      </div>
    </div>
  );
}
