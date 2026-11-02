// One chat with Hermes: a header, the items in one column, and a footer in the same column with
// the files that the chat changed, the prompts that wait, the approval that waits, and the field.
// The list stays at the newest item only while the person is at the end; else a button jumps there.

import type { HermesChatValue, HermesChoice, HermesQueued, HermesStatus } from '@neohar/transport';
import { ArrowDown, Ellipsis, FileDiff, Pencil, ShieldCheck, X } from 'lucide-react';
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '../components/ui/dropdown-menu';
import { Popover, PopoverContent, PopoverTrigger } from '../components/ui/popover';
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from '../components/ui/select';
import { useRows } from '../lib/hooks';
import { cn } from '../lib/utils';
import { Tip } from '../shell/Tip';
import { useProjectionStore } from '../stores';
import { useAttachments } from './attach';
import { Composer } from './Composer';
import { Approval, BlockView, message, TONE_TEXT } from './Items';
import {
  approvalsNote,
  blocks,
  choiceGroups,
  composer,
  contextTone,
  optionOfKey,
  stateOf,
} from './model';

/** How near the end the list counts as at the end, in pixels. */
const END = 48;

export function ChatPane(props: { chat: HermesChatValue; status: HermesStatus | null }) {
  const { chat } = props;
  const { transport, report, input } = useApp();
  const items = useRows(useProjectionStore(transport, `hermes_chat:${chat.id}`));
  const list = useMemo(() => blocks(items), [items]);
  const pinned = chat.approval ? items.find((item) => item.id === chat.approval) : undefined;
  const scroller = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const [away, setAway] = useState(false);

  // The newest item shows while the person is at the end of the list.
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [items, pinned]);

  const onScroll = (): void => {
    const element = scroller.current;
    if (!element) return;
    const end = element.scrollHeight - element.scrollTop - element.clientHeight < END;
    atEnd.current = end;
    setAway(!end);
  };
  const jump = (): void => {
    const element = scroller.current;
    if (!element) return;
    atEnd.current = true;
    element.scrollTop = element.scrollHeight;
    setAway(false);
  };

  // The text of the field, and the id of the text that waits to go: a second try of the same
  // text keeps the id, so the core takes it once.
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef<number | null>(null);
  const { attachments, add, addHashes, remove, clear } = useAttachments(transport, report);
  const can = composer(chat);

  const send = (): void => {
    const value = text;
    if (busy || (value.trim() === '' && attachments.length === 0)) return;
    setBusy(true);
    setError(null);
    pending.current ??= input.nextId();
    transport
      .call('hermes.prompt', {
        chat: chat.id,
        text: value,
        images: attachments.map((attachment) => attachment.image),
        input_id: pending.current,
      })
      .then(() => {
        pending.current = null;
        setText('');
        clear();
        jump();
      })
      .catch((failure) => setError(message(failure)))
      .finally(() => setBusy(false));
  };
  const stop = (): void => {
    transport.call('hermes.cancel', { chat: chat.id }).catch(report);
  };

  const status = error ? (
    <span className="text-destructive">{error}</span>
  ) : chat.turn_text ? (
    <span className="hm-turn">
      <span className="hm-live-dot" aria-hidden="true" />
      {chat.turn_text}
    </span>
  ) : can.note ? (
    <span>{can.note}</span>
  ) : null;

  return (
    <div className="hm-chat">
      <ChatHeader chat={chat} />
      {chat.error ? (
        <div className="hm-banner hm-danger" role="alert">
          <span className="flex-1">{chat.error}</span>
          <Button
            size="xs"
            variant="outline"
            onClick={() => {
              transport.call('hermes.retry', { chat: chat.id }).catch(report);
            }}
          >
            Retry
          </Button>
        </div>
      ) : null}
      <div className="hm-scroll" ref={scroller} onScroll={onScroll}>
        <ol className="hm-items hm-column" aria-label="Messages">
          {list.map((block) => (
            <BlockView
              key={block.kind === 'steps' ? block.head.id : block.item.id}
              chat={chat.id}
              block={block}
              pinned={chat.approval ?? null}
            />
          ))}
        </ol>
      </div>
      <div className="hm-foot">
        {away ? (
          <Button size="xs" variant="secondary" className="hm-jump" onClick={jump}>
            <ArrowDown />
            Jump to latest
          </Button>
        ) : null}
        <div className="hm-column hm-foot-column">
          <Files chat={chat} />
          <Queued
            chat={chat}
            onEdit={(queued) => {
              setText((current) =>
                current.trim() === '' ? queued.text : `${current}\n\n${queued.text}`,
              );
              addHashes(queued.images ?? []);
              pending.current = null;
            }}
          />
          {pinned?.body.type === 'approval' ? (
            <Approval key={pinned.id} chat={chat.id} body={pinned.body} form="pinned" />
          ) : null}
          <Composer
            id={`hermes-${chat.id}`}
            value={text}
            onChange={(value) => {
              setText(value);
              pending.current = null;
            }}
            onSend={send}
            attachments={attachments}
            onAttach={(files) => {
              add(files);
              pending.current = null;
            }}
            onRemove={(key) => {
              remove(key);
              pending.current = null;
            }}
            onStop={can.stop ? stop : undefined}
            onEmptyKey={(key) => {
              if (pinned?.body.type !== 'approval') return false;
              const option = optionOfKey(key, pinned.body.options);
              if (!option) return false;
              transport
                .call('hermes.answer', {
                  chat: chat.id,
                  request: pinned.body.request,
                  option: option.id,
                })
                .catch(report);
              return true;
            }}
            busy={busy}
            placeholder={
              chat.turn_text ? 'Ask Hermes. The prompt waits for this turn.' : 'Ask Hermes'
            }
            autoFocus
            tools={
              <>
                <Choice
                  label="Model"
                  value={chat.model ?? undefined}
                  choices={chat.models ?? []}
                  onPick={(model) => {
                    transport.call('hermes.set', { chat: chat.id, model }).catch(report);
                  }}
                />
                <Choice
                  label="Mode"
                  value={chat.mode ?? undefined}
                  choices={chat.modes ?? []}
                  onPick={(mode) => {
                    transport.call('hermes.set', { chat: chat.id, mode }).catch(report);
                  }}
                />
                <ContextMeter chat={chat} />
                {props.status?.approvals_mode ? (
                  <ApprovalsChip mode={props.status.approvals_mode} />
                ) : null}
              </>
            }
            status={status}
          />
        </div>
      </div>
    </div>
  );
}

function ChatHeader(props: { chat: HermesChatValue }) {
  const { chat } = props;
  const { transport, report, form } = useApp();
  const [open, setOpen] = useState(false);
  useLayer(open);
  const state = stateOf(chat);
  return (
    <header className="hm-head">
      <div className="min-w-0 flex-1">
        <h2 className="hm-title">{chat.title}</h2>
        <div className="hm-meta">
          <span title={chat.cwd}>{chat.folder}</span>
          <span>{chat.time_text}</span>
          {state.tone !== 'dim' ? (
            <span className={TONE_TEXT[state.tone]}>{state.label}</span>
          ) : null}
        </div>
      </div>
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <Tip text="More" hidden={open}>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon-sm" aria-label="Actions of the chat">
              <Ellipsis />
            </Button>
          </DropdownMenuTrigger>
        </Tip>
        <DropdownMenuContent align="end" collisionPadding={8} className="w-[220px]">
          {chat.session && form !== 'phone' ? (
            <DropdownMenuItem
              onSelect={() => {
                transport.call('hermes.copy', { chat: chat.id }).catch(report);
              }}
            >
              Copy the session id
            </DropdownMenuItem>
          ) : null}
          {chat.state === 'disconnected' ? (
            <DropdownMenuItem
              onSelect={() => {
                transport.call('hermes.retry', { chat: chat.id }).catch(report);
              }}
            >
              Connect again
            </DropdownMenuItem>
          ) : null}
          <DropdownMenuSeparator />
          <DropdownMenuItem
            onSelect={() => {
              transport.call('hermes.close', { chat: chat.id }).catch(report);
            }}
          >
            Close the chat
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </header>
  );
}

/** The files that the chat changed, folded into one line; the Git view shows their changes. */
function Files(props: { chat: HermesChatValue }) {
  const { view } = useApp();
  const files = props.chat.files ?? [];
  if (files.length === 0) return null;
  return (
    <details className="hm-files">
      <summary>
        <FileDiff className="size-3.5" aria-hidden="true" />
        <span className="flex-1">{props.chat.files_text}</span>
        <Button
          size="xs"
          variant="ghost"
          onClick={(event) => {
            event.preventDefault();
            view.openGit(props.chat.cwd);
          }}
        >
          Review in Git
        </Button>
      </summary>
      <ul className="hm-file-list">
        {files.map((file) => (
          <li key={file.path} title={file.path}>
            <span className="hm-file-name">{file.name}</span>
            <span className="git-lines">
              <span className="add">+{file.added}</span>{' '}
              <span className="del">−{file.removed}</span>
            </span>
          </li>
        ))}
      </ul>
    </details>
  );
}

/** The prompts that wait for the end of the turn. Each one can come back to the field or go. */
function Queued(props: { chat: HermesChatValue; onEdit: (queued: HermesQueued) => void }) {
  const { transport, report } = useApp();
  const queued = props.chat.queued ?? [];
  if (queued.length === 0) return null;
  const unqueue = (id: string): Promise<unknown> =>
    transport.call('hermes.unqueue', { chat: props.chat.id, id });
  return (
    <ol className="hm-queue" aria-label="Prompts that wait for this turn">
      {queued.map((entry) => (
        <li key={entry.id} className="hm-queued">
          <span className="hm-queued-label">Next</span>
          <span className="hm-queued-text">{entry.text}</span>
          {(entry.images ?? []).map((hash) => (
            <img key={hash} className="hm-queued-image" src={transport.blobUrl(hash)} alt="" />
          ))}
          <Tip text="Edit" side="top">
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label="Edit the prompt"
              onClick={() => {
                unqueue(entry.id).then(() => props.onEdit(entry), report);
              }}
            >
              <Pencil />
            </Button>
          </Tip>
          <Tip text="Remove" side="top">
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label="Remove the prompt"
              onClick={() => {
                unqueue(entry.id).catch(report);
              }}
            >
              <X />
            </Button>
          </Tip>
        </li>
      ))}
    </ol>
  );
}

function Choice(props: {
  label: string;
  value: string | undefined;
  choices: HermesChoice[];
  onPick: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  useLayer(open);
  if (props.choices.length === 0) return null;
  const current = props.choices.find((choice) => choice.id === props.value);
  return (
    <Select
      {...(props.value ? { value: props.value } : {})}
      open={open}
      onOpenChange={setOpen}
      onValueChange={props.onPick}
    >
      <SelectTrigger
        size="sm"
        className="hm-choice border-transparent bg-transparent px-2 text-xs text-muted-foreground shadow-none hover:text-foreground data-[size=sm]:h-7 dark:bg-transparent dark:hover:bg-(--bg-hover)"
        aria-label={props.label}
      >
        <SelectValue placeholder={props.label}>
          {current ? (current.short ?? current.name) : undefined}
        </SelectValue>
      </SelectTrigger>
      <SelectContent position="popper" side="top" align="start">
        {choiceGroups(props.choices).map((group) => (
          <SelectGroup key={group.group ?? ''}>
            {group.group ? <SelectLabel>{group.group}</SelectLabel> : null}
            {group.choices.map((choice) => (
              <SelectItem key={choice.id} value={choice.id}>
                {choice.short ?? choice.name}
              </SelectItem>
            ))}
          </SelectGroup>
        ))}
      </SelectContent>
    </Select>
  );
}

/** A ring that fills with the context window. */
function ContextMeter(props: { chat: HermesChatValue }) {
  const percent = props.chat.context_percent;
  if (percent === undefined || percent === null) return null;
  const radius = 6;
  const length = 2 * Math.PI * radius;
  return (
    <Tip text={`Context: ${props.chat.context_text ?? `${percent}%`}`} side="top">
      <span
        className={cn('hm-meter', TONE_TEXT[contextTone(percent)])}
        role="img"
        tabIndex={0}
        aria-label={`Context: ${props.chat.context_text ?? `${percent}%`}`}
      >
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <circle cx="8" cy="8" r={radius} className="hm-meter-track" />
          <circle
            cx="8"
            cy="8"
            r={radius}
            className="hm-meter-fill"
            strokeDasharray={`${(percent / 100) * length} ${length}`}
          />
        </svg>
      </span>
    </Tip>
  );
}

/** The `approvals.mode` of Hermes, with what it means for this chat. */
function ApprovalsChip(props: { mode: string }) {
  const [open, setOpen] = useState(false);
  useLayer(open);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="xs" className="hm-chip" aria-label="Approvals of Hermes">
          <ShieldCheck />
          <span className="capitalize">{props.mode}</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent side="top" align="start" className="hm-popover">
        <p className="font-medium">Approvals: {props.mode}</p>
        <p className="text-muted-foreground">{approvalsNote(props.mode)}</p>
      </PopoverContent>
    </Popover>
  );
}
