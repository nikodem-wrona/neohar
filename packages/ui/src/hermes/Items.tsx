// The items of a chat with Hermes. A turn reads as a short log: the prompt of the person, the
// steps of Hermes folded into one line under a thin rail, and the answer as text. The steps of a
// group stay open while one runs, and fold when they are done.

import type { HermesItem, HermesItemBody, HermesOption } from '@neohar/transport';
import { RpcError } from '@neohar/transport';
import {
  Brain,
  Check,
  ChevronRight,
  Circle,
  CircleCheck,
  CircleDot,
  Copy,
  FileText,
  Globe,
  type LucideIcon,
  Pencil,
  Search,
  SquareTerminal,
  Wrench,
} from 'lucide-react';
import { type KeyboardEvent, useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import { Dialog, DialogContent, DialogTitle } from '../components/ui/dialog';
import { Kbd } from '../components/ui/kbd';
import { writeClipboard } from '../input/clipboard';
import { cn } from '../lib/utils';
import { Diff } from '../rich/Diff';
import { RichHtml } from '../rich/RichHtml';
import { Tip } from '../shell/Tip';
import {
  answerLine,
  type Block,
  optionOfKey,
  type Tone,
  type ToolIcon,
  toolIcon,
  toolTone,
} from './model';

export const TONE_TEXT: Record<Tone, string> = {
  live: 'text-live',
  caution: 'text-caution',
  danger: 'text-destructive',
  dim: 'text-muted-foreground',
};

const ICON: Record<ToolIcon, LucideIcon> = {
  read: FileText,
  edit: Pencil,
  execute: SquareTerminal,
  search: Search,
  fetch: Globe,
  think: Brain,
  other: Wrench,
};

type ApprovalBody = Extract<HermesItemBody, { type: 'approval' }>;

export function message(failure: unknown): string {
  return failure instanceof RpcError ? failure.message : String(failure);
}

/** A mark that turns while a step runs. Without motion, it stands still. */
function Spinner() {
  return <span className="hm-spinner" aria-hidden="true" />;
}

export function BlockView(props: { chat: string; block: Block; pinned: string | null }) {
  const { block } = props;
  if (block.kind === 'steps')
    return <Steps chat={props.chat} head={block.head} steps={block.steps} />;
  return <ItemView chat={props.chat} item={block.item} pinned={props.pinned} />;
}

function Steps(props: { chat: string; head: HermesItem; steps: HermesItem[] }) {
  const body = props.head.body;
  // The choice of the person wins; without one, the group is open while a step runs.
  const [chosen, setChosen] = useState<boolean | null>(null);
  if (body.type !== 'steps') return null;
  const open = chosen ?? body.running;
  return (
    <li className="hm-steps" data-open={open ? 'true' : undefined}>
      <button
        type="button"
        className="hm-steps-head"
        aria-expanded={open}
        onClick={() => setChosen(!open)}
      >
        {body.running ? <Spinner /> : <ChevronRight className="hm-chevron" aria-hidden="true" />}
        <span className="truncate">{body.text}</span>
      </button>
      {open ? (
        <ol className="hm-rail" aria-label="Steps">
          {props.steps.map((step) => (
            <li key={step.id}>
              <Step body={step.body} />
            </li>
          ))}
        </ol>
      ) : null}
    </li>
  );
}

function Step(props: { body: HermesItemBody }) {
  const { body } = props;
  if (body.type === 'thought') {
    return (
      <details className="hm-step">
        <summary className="hm-step-line">
          <Brain className="hm-step-icon" aria-hidden="true" />
          <span className="truncate">{body.title || 'Thought'}</span>
        </summary>
        <div className="hm-step-body hm-thought">
          <RichHtml html={body.markdown.html} />
        </div>
      </details>
    );
  }
  if (body.type !== 'tool') return null;
  const Icon = ICON[toolIcon(body.kind)];
  const tone = toolTone(body.status);
  const line = (
    <>
      <Icon className="hm-step-icon" aria-hidden="true" />
      <span className="hm-step-title">{body.title || body.kind}</span>
      {body.status === 'running' ? (
        <Spinner />
      ) : body.status === 'failed' ? (
        <span className={cn('hm-step-status', TONE_TEXT[tone])}>failed</span>
      ) : null}
    </>
  );
  if (!body.output && !body.diff) return <div className="hm-step-line">{line}</div>;
  return (
    <details className="hm-step">
      <summary className="hm-step-line">{line}</summary>
      <div className="hm-step-body">
        {body.diff ? <Diff value={body.diff} /> : null}
        {body.output ? <RichHtml html={body.output.html} /> : null}
      </div>
    </details>
  );
}

function ItemView(props: { chat: string; item: HermesItem; pinned: string | null }) {
  const { item } = props;
  const body = item.body;
  switch (body.type) {
    case 'prompt':
      return (
        <li className="hm-prompt">
          {body.images?.length ? <PromptImages hashes={body.images} /> : null}
          {body.markdown.html.trim() !== '' ? (
            <div className="hm-prompt-text">
              <RichHtml html={body.markdown.html} />
            </div>
          ) : null}
        </li>
      );
    case 'assistant':
      return (
        <li className="hm-answer">
          <div className={cn('hm-answer-text', body.streaming && 'hm-streaming')}>
            <RichHtml html={body.markdown.html} />
          </div>
          {body.streaming ? null : (
            <div className="hm-answer-tools">
              <CopyButton chat={props.chat} item={item.id} />
            </div>
          )}
        </li>
      );
    case 'steps':
      return null;
    case 'thought':
    case 'tool':
      // A step without its group, for example after a reset of the list.
      return (
        <li className="hm-rail hm-rail-alone">
          <Step body={body} />
        </li>
      );
    case 'plan':
      return (
        <li>
          <ul className="hm-plan" aria-label="Plan">
            {body.entries.map((entry, at) => {
              const Icon =
                entry.status === 'completed'
                  ? CircleCheck
                  : entry.status === 'in_progress'
                    ? CircleDot
                    : Circle;
              return (
                // The steps of a plan do not move: their place is their key.
                <li
                  key={at}
                  className={cn(entry.status === 'completed' && 'hm-plan-done')}
                  data-status={entry.status}
                >
                  <Icon className="hm-plan-icon" aria-hidden="true" />
                  <span>{entry.text}</span>
                </li>
              );
            })}
          </ul>
        </li>
      );
    case 'approval':
      return (
        <li>
          <Approval
            chat={props.chat}
            body={body}
            form={body.state === 'open' && props.pinned === item.id ? 'stub' : 'record'}
          />
        </li>
      );
    case 'notice':
      return <li className="hm-note">{body.text}</li>;
    case 'turn_end':
      return <li className="hm-turn-end">{body.text}</li>;
  }
}

/** Copies the text of an answer. The desk writes the clipboard through its host; a phone itself. */
/** The images of a prompt. A click shows one in full size. */
function PromptImages(props: { hashes: string[] }) {
  const { transport } = useApp();
  const [open, setOpen] = useState<string | null>(null);
  useLayer(open !== null);
  return (
    <>
      <ul className="hm-prompt-images" aria-label="Images">
        {props.hashes.map((hash, index) => (
          <li key={`${hash}-${index}`}>
            <button
              type="button"
              className="hm-prompt-image"
              aria-label={`Show image ${index + 1}`}
              onClick={() => setOpen(hash)}
            >
              <img src={transport.blobUrl(hash)} alt={`Image ${index + 1}`} />
            </button>
          </li>
        ))}
      </ul>
      <Dialog open={open !== null} onOpenChange={(next) => (next ? null : setOpen(null))}>
        <DialogContent className="hm-image-view w-auto p-2 sm:max-w-[min(90vw,1200px)]">
          <DialogTitle className="sr-only">Image</DialogTitle>
          {open ? <img src={transport.blobUrl(open)} alt="" /> : null}
        </DialogContent>
      </Dialog>
    </>
  );
}

function CopyButton(props: { chat: string; item: string }) {
  const { transport, form, report } = useApp();
  const [copied, setCopied] = useState(false);
  const copy = (): void => {
    const params = { chat: props.chat, item: props.item };
    const done = (): void => setCopied(true);
    if (form !== 'phone') {
      transport.call('hermes.copy', params).then(done, report);
      return;
    }
    const text = transport
      .call('hermes.copy', { ...params, return_text: true })
      .then((result) => result.text ?? '');
    writeClipboard(text).then(done, report);
  };
  return (
    <Tip text={copied ? 'Copied' : 'Copy'} side="top">
      <Button
        variant="ghost"
        size="icon-xs"
        aria-label="Copy the answer"
        onClick={copy}
        onPointerLeave={() => setCopied(false)}
      >
        {copied ? <Check /> : <Copy />}
      </Button>
    </Tip>
  );
}

/**
 * An approval. `pinned`: the open approval above the field, with its answers. `stub`: its place in
 * the chat while it is pinned. `record`: an approval in the history, with its answer.
 */
export function Approval(props: {
  chat: string;
  body: ApprovalBody;
  form: 'pinned' | 'stub' | 'record';
}) {
  const { transport } = useApp();
  const { body } = props;
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (props.form === 'stub') {
    return (
      <div className="hm-approval hm-approval-stub">
        <span className="truncate">{body.title}</span>
        <span className="text-muted-foreground">Answer below</span>
      </div>
    );
  }

  const after = answerLine(body.state, body.answer ?? undefined);
  if (props.form === 'record' || after) {
    return (
      <div className="hm-approval hm-approval-closed" role="group" aria-label="Approval">
        <div className="font-medium">{body.title}</div>
        {body.detail ? <RichHtml html={body.detail.html} /> : null}
        {after ? <p className="text-muted-foreground">{after}</p> : null}
      </div>
    );
  }

  const pick = (option: HermesOption): void => {
    if (busy) return;
    setBusy(true);
    setError(null);
    transport
      .call('hermes.answer', { chat: props.chat, request: body.request, option: option.id })
      .catch((failure) => setError(message(failure)))
      .finally(() => setBusy(false));
  };
  const onKey = (event: KeyboardEvent<HTMLDivElement>): void => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const option = optionOfKey(event.key, body.options);
    if (!option) return;
    event.preventDefault();
    event.stopPropagation();
    pick(option);
  };

  return (
    <div
      className="hm-approval hm-approval-open"
      role="group"
      aria-label={`Approval: ${body.title}`}
      tabIndex={-1}
      onKeyDown={onKey}
    >
      <div className="hm-approval-head">
        <span className="font-medium">{body.title}</span>
        {body.deadline_text ? <span className="hm-deadline">{body.deadline_text}</span> : null}
      </div>
      {body.detail ? (
        <div className="hm-approval-detail">
          <RichHtml html={body.detail.html} />
        </div>
      ) : null}
      {body.diff ? (
        <div className="hm-approval-diff">
          <Diff value={body.diff} />
        </div>
      ) : null}
      <div className="hm-approval-options">
        {body.options.map((option, at) => (
          <Button
            key={option.id}
            size="sm"
            variant={option.allow ? (at === 0 ? 'default' : 'secondary') : 'outline'}
            disabled={busy}
            onClick={() => pick(option)}
          >
            {option.label}
            {at < 9 ? <Kbd className="hm-option-key">{at + 1}</Kbd> : null}
          </Button>
        ))}
      </div>
      {error ? (
        <p className="card-error" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
