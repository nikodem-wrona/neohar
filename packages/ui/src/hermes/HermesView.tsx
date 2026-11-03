// The Hermes view: chats with Hermes Agent, as a full view in the middle of the window, as the
// Git view is. The left column lists the open chats by folder; the middle shows one chat, or the
// field of a new chat.
//
// The core runs `hermes acp` and owns everything: `hermes_chats` has the chats with their state,
// and `hermes_chat:<chat>` the items of one chat as sanitized HTML, in their order. The view sends
// `hermes.*` calls and draws what comes back. Hermes keeps running a turn when the window or the
// app closes. A right click on a chat opens its menu: close it, or delete it with its session.

import type { HermesChatValue, HermesStatus } from '@neohar/transport';
import { FolderOpen, SquarePen, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from '../components/ui/context-menu';
import { ScrollArea } from '../components/ui/scroll-area';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../components/ui/select';
import { windowFolder } from '../files/folder';
import { useRows } from '../lib/hooks';
import { cn } from '../lib/utils';
import { Tip } from '../shell/Tip';
import { useProjectionStore } from '../stores';
import { ChatPane } from './ChatPane';
import { useAttachments } from './attach';
import { Composer } from './Composer';
import { DeleteConfirm } from './DeleteConfirm';
import { message } from './Items';
import { folderChoices, listRows, stateOf } from './model';

/** The draft of a new chat, in place of a chat id. */
const NEW = 'new';

export function HermesView() {
  const { stores, transport, windowId, view } = useApp();
  const chats = useRows(useProjectionStore(transport, 'hermes_chats'));
  const [selected, setSelected] = useState<string | null>(null);
  const [status, setStatus] = useState<HermesStatus | null>(null);
  const [checkError, setCheckError] = useState<string | null>(null);
  // The chat that the field of a new chat started, until `hermes_chats` has it.
  const [started, setStarted] = useState<string | null>(null);
  // The chat that the question before a delete asks about.
  const [deleting, setDeleting] = useState<HermesChatValue | null>(null);
  const root = useRef<HTMLElement>(null);
  const found = chats.find((chat) => chat.id === selected);
  const shown =
    selected === NEW || (selected !== null && selected === started && !found)
      ? undefined
      : (found ?? chats[0]);

  useEffect(() => {
    root.current?.focus();
    transport
      .call('hermes.check', {})
      .then(setStatus)
      .catch((failure) => setCheckError(message(failure)));
  }, [transport]);

  // Hermes cannot run here: the view says why, above everything.
  const problem =
    checkError ?? (status && !status.ok ? (status.message ?? 'Hermes is not ready.') : null);

  return (
    <section
      className="hm-view"
      aria-label="Hermes view"
      tabIndex={-1}
      ref={root}
      onKeyDown={(event) => {
        if (event.key === 'Escape' && event.target === event.currentTarget) view.closeHermes();
      }}
    >
      {problem ? (
        <p className="hm-banner hm-danger" role="alert">
          {problem}
        </p>
      ) : null}
      <div className="hm-body">
        <nav className="hm-side" aria-label="Chats">
          <div className="hm-side-head">
            <span className="hm-side-title">Hermes</span>
            <Tip text="New chat">
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="New chat"
                aria-pressed={selected === NEW || chats.length === 0}
                onClick={() => setSelected(NEW)}
              >
                <SquarePen />
              </Button>
            </Tip>
          </div>
          {/* Radix wraps the list in a `display: table` div that grows to the longest title:
              make it a block, so a long title ends in an ellipsis in the column. */}
          <ScrollArea className="min-h-0 flex-1 [&>[data-slot=scroll-area-viewport]>div]:block!">
            <ul className="hm-list">
              {listRows(chats).map((row) =>
                row.kind === 'folder' ? (
                  <li key={`folder:${row.cwd}`} className="hm-folder" title={row.cwd}>
                    {row.folder}
                  </li>
                ) : (
                  <ChatRow
                    key={row.chat.id}
                    chat={row.chat}
                    selected={row.chat.id === shown?.id}
                    onSelect={() => setSelected(row.chat.id)}
                    onDelete={() => setDeleting(row.chat)}
                  />
                ),
              )}
            </ul>
          </ScrollArea>
        </nav>
        {shown ? (
          <ChatPane key={shown.id} chat={shown} status={status} />
        ) : (
          <NewChat
            folders={folderChoices(windowFolder(stores, windowId) ?? null, chats)}
            onStarted={(chat) => {
              setStarted(chat);
              setSelected(chat);
            }}
          />
        )}
      </div>
      {deleting ? <DeleteConfirm chat={deleting} onDone={() => setDeleting(null)} /> : null}
    </section>
  );
}

function ChatRow(props: {
  chat: HermesChatValue;
  selected: boolean;
  onSelect: () => void;
  onDelete: () => void;
}) {
  const { transport, report, form } = useApp();
  const state = stateOf(props.chat);
  const [menuOpen, setMenuOpen] = useState(false);
  useLayer(menuOpen);
  const close = (): void => {
    transport.call('hermes.close', { chat: props.chat.id }).catch(report);
  };
  const row = (
    <li className={cn('hm-row', props.selected && 'selected', menuOpen && 'menu-open')}>
      <button
        type="button"
        className="hm-row-main"
        aria-current={props.selected ? 'true' : undefined}
        title={props.chat.cwd}
        onClick={props.onSelect}
      >
        <span className="hm-row-title">{props.chat.title}</span>
        <span className="hm-row-meta">
          {state.code !== 'IDLE' ? (
            <span className="agent-code" data-code={state.code} aria-label={state.label}>
              {state.code === 'WAIT' && (props.chat.pending ?? 0) > 1
                ? `WAIT ${props.chat.pending}`
                : state.code}
            </span>
          ) : null}
          <span>{props.chat.time_text}</span>
        </span>
      </button>
      <Tip text={'Close the chat\nThe session stays in Hermes.'}>
        <Button
          variant="ghost"
          size="icon-xs"
          className="hm-row-close"
          aria-label={`Close ${props.chat.title}`}
          onClick={close}
        >
          <X />
        </Button>
      </Tip>
    </li>
  );
  if (form === 'phone') return row;
  return (
    <ContextMenu onOpenChange={setMenuOpen}>
      <ContextMenuTrigger asChild>{row}</ContextMenuTrigger>
      <ContextMenuContent aria-label={`Actions of ${props.chat.title}`} className="w-[220px]">
        <ContextMenuItem onSelect={close}>Close chat</ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem variant="destructive" onSelect={props.onDelete}>
          Delete chat…
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/**
 * The field of a new chat. The first prompt starts the chat in the folder that the picker shows:
 * the folder of the window, or the folder of an open chat.
 */
function NewChat(props: {
  folders: { cwd: string; name: string }[];
  onStarted: (chat: string) => void;
}) {
  const { transport, report } = useApp();
  const [text, setText] = useState('');
  const { attachments, add, remove } = useAttachments(transport, report);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  useLayer(open);
  const folder = props.folders.find((f) => f.cwd === picked) ?? props.folders[0];

  const send = (): void => {
    if (!folder || busy || (text.trim() === '' && attachments.length === 0)) return;
    setBusy(true);
    setError(null);
    transport
      .call('hermes.start', {
        cwd: folder.cwd,
        prompt: text,
        images: attachments.map((attachment) => attachment.image),
      })
      .then((started) => props.onStarted(started.chat))
      .catch((failure) => {
        setError(message(failure));
        setBusy(false);
      });
  };

  return (
    <div className="hm-chat hm-new">
      <div className="hm-column hm-new-column">
        <h2 className="hm-new-title">New chat</h2>
        {folder ? (
          <div className="hm-new-folder">
            <span>Hermes works in</span>
            <Select value={folder.cwd} open={open} onOpenChange={setOpen} onValueChange={setPicked}>
              <SelectTrigger
                size="sm"
                className="hm-folder-pick border-transparent px-2 text-foreground shadow-none data-[size=sm]:h-7 dark:bg-transparent dark:hover:bg-(--bg-hover)"
                aria-label="Folder of the chat"
                title={folder.cwd}
              >
                <FolderOpen />
                <SelectValue />
              </SelectTrigger>
              <SelectContent position="popper" align="start">
                {props.folders.map((choice) => (
                  <SelectItem key={choice.cwd} value={choice.cwd} title={choice.cwd}>
                    {choice.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        ) : (
          <p className="hm-new-folder">
            This window has no folder. Open a pane in a folder, and Hermes works there.
          </p>
        )}
        {folder ? (
          <Composer
            id="hermes-new"
            value={text}
            onChange={setText}
            onSend={send}
            attachments={attachments}
            onAttach={add}
            onRemove={remove}
            busy={busy}
            placeholder="Ask Hermes"
            autoFocus
            status={error ? <span className="text-destructive">{error}</span> : null}
          />
        ) : null}
      </div>
    </div>
  );
}
