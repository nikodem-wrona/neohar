// What the Hermes view shows for the facts of `hermes_chats` and `hermes_chat:<chat>`: the words
// and the colour of a state, what the composer can do, and the blocks of a chat. The core gives
// the facts, their order and their texts; this file only names them and puts the steps of a group
// together.

import type {
  HermesAnswerState,
  HermesChatValue,
  HermesChoice,
  HermesItem,
  HermesOption,
  HermesToolStatus,
} from '@neohar/transport';

/** The colours of the chrome (`styles/tokens.css`): green works, amber waits for a person. */
export type Tone = 'live' | 'caution' | 'danger' | 'dim';

/**
 * The state of a chat: its word, the code of four letters that the board also uses, and its tone.
 * An idle chat has no colour, as an idle agent on the board has none.
 */
export function stateOf(chat: Pick<HermesChatValue, 'state' | 'guessed' | 'pending'>): {
  label: string;
  code: string;
  tone: Tone;
} {
  switch (chat.state) {
    case 'starting':
      return { label: 'Starting', code: 'INIT', tone: 'dim' };
    case 'idle':
      return { label: 'Idle', code: 'IDLE', tone: 'dim' };
    case 'working':
      return { label: chat.guessed ? 'Working?' : 'Working', code: 'WORK', tone: 'live' };
    case 'waiting':
      return {
        label: (chat.pending ?? 0) > 1 ? `${chat.pending} approvals wait` : 'An approval waits',
        code: 'WAIT',
        tone: 'caution',
      };
    case 'disconnected':
      return { label: 'Disconnected', code: 'ERR', tone: 'danger' };
  }
}

/**
 * What the composer can do now. A prompt during a turn waits in the queue of neohar until the turn
 * ends; the field is never closed.
 */
export function composer(chat: Pick<HermesChatValue, 'state'>): {
  stop: boolean;
  note: string | null;
} {
  switch (chat.state) {
    case 'starting':
      return { stop: false, note: 'Hermes starts. A prompt waits for the session.' };
    case 'working':
      return { stop: true, note: null };
    case 'waiting':
      return { stop: true, note: 'Hermes waits for your answer.' };
    case 'disconnected':
      return { stop: false, note: 'Hermes is disconnected. A prompt starts it again.' };
    case 'idle':
      return { stop: false, note: null };
  }
}

/** The tone of the status of a tool call. */
export function toolTone(status: HermesToolStatus): Tone {
  switch (status) {
    case 'running':
      return 'live';
    case 'done':
      return 'dim';
    case 'failed':
      return 'danger';
  }
}

export type ToolIcon = 'read' | 'edit' | 'execute' | 'search' | 'fetch' | 'think' | 'other';

/** The icon of a tool call, from its ACP kind. */
export function toolIcon(kind: string): ToolIcon {
  switch (kind) {
    case 'read':
    case 'edit':
    case 'execute':
    case 'search':
    case 'fetch':
    case 'think':
      return kind;
    case 'delete':
    case 'move':
      return 'edit';
    default:
      return 'other';
  }
}

/** The line under an approval that is no longer open. */
export function answerLine(state: HermesAnswerState, answer: string | undefined): string | null {
  switch (state) {
    case 'open':
      return null;
    case 'answered':
      return `Answered: ${answer ?? ''}`.trim();
    case 'expired':
      return 'Nobody answered in time, so Hermes denied it.';
    case 'gone':
      return 'The request ended without an answer.';
  }
}

/** The name of the last folder of a path, for the folder of the window before a chat exists. */
export function folderName(path: string): string {
  const parts = path.split('/').filter((part) => part !== '');
  return parts.at(-1) ?? path;
}

/** One block of a chat: an item, or a `steps` item with the steps that name it. */
export type Block =
  { kind: 'item'; item: HermesItem } | { kind: 'steps'; head: HermesItem; steps: HermesItem[] };

/**
 * The blocks of a chat, in the order of the core. A step follows its `steps` item, so a step
 * joins the block before it when it names that block.
 */
export function blocks(items: readonly HermesItem[]): Block[] {
  const out: Block[] = [];
  for (const item of items) {
    const last = out.at(-1);
    if (item.body.type === 'steps') {
      out.push({ kind: 'steps', head: item, steps: [] });
    } else if (item.group && last?.kind === 'steps' && last.head.id === item.group) {
      last.steps.push(item);
    } else {
      out.push({ kind: 'item', item });
    }
  }
  return out;
}

/** A row of the list of chats: the heading of a folder, or a chat. */
export type ListRow =
  { kind: 'folder'; folder: string; cwd: string } | { kind: 'chat'; chat: HermesChatValue };

/**
 * The rows of the list. The core orders the chats by folder, so a heading goes where the folder
 * changes. Two folders with the same name keep two headings.
 */
export function listRows(chats: readonly HermesChatValue[]): ListRow[] {
  const out: ListRow[] = [];
  let cwd: string | null = null;
  for (const chat of chats) {
    if (chat.cwd !== cwd) {
      cwd = chat.cwd;
      out.push({ kind: 'folder', folder: chat.folder ?? '', cwd });
    }
    out.push({ kind: 'chat', chat });
  }
  return out;
}

/** The option that a digit key picks: 1 is the first option. */
export function optionOfKey(key: string, options: readonly HermesOption[]): HermesOption | null {
  if (!/^[1-9]$/.test(key)) return null;
  return options[Number(key) - 1] ?? null;
}

/** The tone of the meter of the context window: amber when little room is left. */
export function contextTone(percent: number): Tone {
  return percent >= 80 ? 'caution' : 'dim';
}

/** What `approvals.mode` of Hermes means for the chat, for the popover of its chip. */
export function approvalsNote(mode: string): string {
  switch (mode) {
    case 'manual':
      return 'Hermes asks here before it runs a shell command or edits a file.';
    case 'off':
      return 'Hermes runs shell commands without asking. File edits ask here. To make shell commands ask, run `hermes config set approvals.mode manual`.';
    default:
      return 'Hermes runs the shell commands that it thinks are safe without asking. File edits ask here. To make every command ask, run `hermes config set approvals.mode manual`.';
  }
}

/** The choices of a list, in runs of the same group. The core keeps each group together. */
export function choiceGroups(
  choices: readonly HermesChoice[],
): { group: string | null; choices: HermesChoice[] }[] {
  const out: { group: string | null; choices: HermesChoice[] }[] = [];
  for (const choice of choices) {
    const group = choice.group ?? null;
    const last = out.at(-1);
    if (last && last.group === group) last.choices.push(choice);
    else out.push({ group, choices: [choice] });
  }
  return out;
}

/**
 * The folders that a new chat can start in: the folder of the window first, then the folders of
 * the open chats in the order of the list. Each path once.
 */
export function folderChoices(
  windowFolder: string | null,
  chats: readonly HermesChatValue[],
): { cwd: string; name: string }[] {
  const out: { cwd: string; name: string }[] = [];
  if (windowFolder) out.push({ cwd: windowFolder, name: folderName(windowFolder) });
  for (const row of listRows(chats)) {
    if (row.kind === 'folder' && row.cwd !== windowFolder) {
      out.push({ cwd: row.cwd, name: row.folder || folderName(row.cwd) });
    }
  }
  return out;
}
