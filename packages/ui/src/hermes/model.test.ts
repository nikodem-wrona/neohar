import type { HermesChatValue, HermesItem, HermesItemBody } from '@neohar/transport';
import { describe, expect, test } from 'bun:test';
import {
  answerLine,
  approvalsNote,
  blocks,
  choiceGroups,
  composer,
  contextTone,
  folderChoices,
  folderName,
  listRows,
  optionOfKey,
  stateOf,
  toolIcon,
  toolTone,
} from './model';

function item(id: string, body: HermesItemBody, group?: string): HermesItem {
  return { id, at: '0', body, ...(group ? { group } : {}) };
}

const html = { html: '<p>x</p>' };

function chat(id: string, folder: string): HermesChatValue {
  return {
    id,
    folder,
    cwd: `/w/${folder}`,
    state: 'idle',
    title: id,
    started_at: '0',
    time_text: 'now',
  };
}

describe('the Hermes view model', () => {
  test('a state has the colours of the board', () => {
    expect(stateOf({ state: 'idle', guessed: false, pending: 0 })).toEqual({
      label: 'Idle',
      code: 'IDLE',
      tone: 'dim',
    });
    expect(stateOf({ state: 'working', guessed: false, pending: 0 }).tone).toBe('live');
    expect(stateOf({ state: 'working', guessed: true, pending: 0 }).label).toBe('Working?');
    expect(stateOf({ state: 'waiting', guessed: false, pending: 2 })).toEqual({
      label: '2 approvals wait',
      code: 'WAIT',
      tone: 'caution',
    });
    expect(stateOf({ state: 'disconnected', guessed: false, pending: 0 }).tone).toBe('danger');
  });

  test('the composer can stop only a turn', () => {
    expect(composer({ state: 'idle' })).toEqual({ stop: false, note: null });
    expect(composer({ state: 'working' }).stop).toBe(true);
    expect(composer({ state: 'waiting' }).note).toBe('Hermes waits for your answer.');
  });

  test('a tool has an icon and a tone', () => {
    expect(toolIcon('execute')).toBe('execute');
    expect(toolIcon('move')).toBe('edit');
    expect(toolIcon('switch_mode')).toBe('other');
    expect(toolTone('running')).toBe('live');
    expect(toolTone('failed')).toBe('danger');
  });

  test('an answer has a line', () => {
    expect(answerLine('open', undefined)).toBeNull();
    expect(answerLine('answered', 'Allow once')).toBe('Answered: Allow once');
    expect(answerLine('expired', undefined)).toContain('denied');
  });

  test('the steps of a group join their block', () => {
    const items = [
      item('1', { type: 'prompt', markdown: html }),
      item('2', { type: 'steps', text: 'Read 2 files', running: false }),
      item('3', { type: 'tool', title: 'a', kind: 'read', status: 'done' }, '2'),
      item('4', { type: 'tool', title: 'b', kind: 'read', status: 'done' }, '2'),
      item('5', { type: 'assistant', markdown: html }),
      // A step whose group is not the block before it shows alone.
      item('6', { type: 'tool', title: 'c', kind: 'read', status: 'done' }, '2'),
    ];
    const out = blocks(items);
    expect(out.map((b) => b.kind)).toEqual(['item', 'steps', 'item', 'item']);
    const steps = out[1];
    expect(steps?.kind === 'steps' ? steps.steps.map((s) => s.id) : []).toEqual(['3', '4']);
  });

  test('a folder heading goes where the folder changes', () => {
    const rows = listRows([chat('a', 'app'), chat('b', 'app'), chat('c', 'web')]);
    expect(rows.map((r) => (r.kind === 'folder' ? `#${r.folder}` : r.chat.id))).toEqual([
      '#app',
      'a',
      'b',
      '#web',
      'c',
    ]);
  });

  test('a digit picks an option', () => {
    const options = [
      { id: 'once', label: 'Allow once', allow: true },
      { id: 'deny', label: 'Deny', allow: false },
    ];
    expect(optionOfKey('2', options)?.id).toBe('deny');
    expect(optionOfKey('3', options)).toBeNull();
    expect(optionOfKey('a', options)).toBeNull();
  });

  test('the meter and the approvals chip have their words', () => {
    expect(contextTone(85)).toBe('caution');
    expect(contextTone(20)).toBe('dim');
    expect(approvalsNote('manual')).toContain('asks here');
    expect(approvalsNote('smart')).toContain('File edits ask');
  });

  test('a folder has a short name', () => {
    expect(folderName('/Users/me/project/')).toBe('project');
    expect(folderName('/')).toBe('/');
  });
});

test('the choices of a list come in runs of a group', () => {
  const groups = choiceGroups([
    { id: 'a', name: 'A · 1', group: 'A', short: '1' },
    { id: 'b', name: 'A · 2', group: 'A', short: '2' },
    { id: 'c', name: 'C' },
  ]);
  expect(groups.map((g) => [g.group, g.choices.length])).toEqual([
    ['A', 2],
    [null, 1],
  ]);
});

test('a new chat can start in the folder of the window or of a chat', () => {
  // The core keeps the chats of a folder together.
  const choices = folderChoices('/w/web', [chat('a', 'app'), chat('c', 'app'), chat('b', 'web')]);
  expect(choices).toEqual([
    { cwd: '/w/web', name: 'web' },
    { cwd: '/w/app', name: 'app' },
  ]);
  expect(folderChoices(null, []).length).toBe(0);
});
