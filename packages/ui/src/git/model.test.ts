import { expect, test } from 'bun:test';
import type {
  GitAgent,
  GitBranchValue,
  GitHead,
  GitTrustAsk,
  GitWorktreeValue,
} from '@neohar/transport';
import {
  agentLabel,
  agentsLabel,
  agentTone,
  agentsTone,
  bodyFolds,
  folderText,
  positionText,
  stepIndex,
  stepOfKey,
  agentsText,
  branchFacts,
  branchGroups,
  branchTitle,
  commitLabels,
  diffRows,
  fetchButton,
  isAbsolutePath,
  lastPart,
  matches,
  moveIndex,
  questionOf,
  trackText,
  trustPrompt,
  visibleRows,
  worktreeFacts,
} from './model';

const agent = (state: GitAgent['state'], harness: GitAgent['harness'] = 'claude'): GitAgent => ({
  run: 'R1',
  pane: 'P1',
  harness,
  state,
});

test('an agent is its harness and its state in words', () => {
  expect(agentLabel(agent('working'))).toBe('Claude Code · working');
  expect(agentLabel(agent('idle', 'codex'))).toBe('Codex · idle');
  expect(agentLabel(agent('waiting'))).toBe('Claude Code · waits for you');
  expect(agentsLabel([agent('working'), agent('idle', 'codex')])).toBe(
    'Claude Code · working, Codex · idle',
  );
  expect(agentsLabel([])).toBeNull();
  expect(agentsText([agent('working')])).toBe('1 agent in this worktree');
  expect(agentsText([agent('working'), agent('idle')])).toBe('2 agents in this worktree');
  expect(agentsText(undefined)).toBeNull();
});

test('ahead and behind are arrows, and an even branch has none', () => {
  expect(trackText(1, 3)).toBe('1↑ 3↓');
  expect(trackText(0, 2)).toBe('2↓');
  expect(trackText(0, 0)).toBe('');
  expect(trackText(undefined, undefined)).toBe('');
});

const worktree = (fields: Partial<GitWorktreeValue>): GitWorktreeValue => ({
  path: '/w/app',
  name: 'app',
  ...fields,
});

test('a worktree row says its branch, whether it is clean, and a gone folder', () => {
  expect(worktreeFacts(worktree({ branch: 'main', dirty: 0 }))).toBe('main · clean');
  expect(worktreeFacts(worktree({ branch: 'topic', dirty: 4, locked: true }))).toBe(
    'topic · 4 changed · locked',
  );
  expect(worktreeFacts(worktree({ commit: '0123456' }))).toBe('detached at 0123456');
  expect(worktreeFacts(worktree({ prunable: true, branch: 'old' }))).toBe('the folder is gone');
});

const branch = (fields: Partial<GitBranchValue>): GitBranchValue => ({
  name: 'main',
  reference: 'refs/heads/main',
  kind: 'local',
  ...fields,
});

test('the branch groups keep the order of the core and leave out the empty ones', () => {
  const rows = [
    branch({ name: 'main', current: true }),
    branch({ name: 'old', recent: true }),
    branch({ name: 'newer' }),
    branch({ name: 'origin/main', kind: 'remote', reference: 'refs/remotes/origin/main' }),
  ];
  const groups = branchGroups(rows);
  expect(groups.map((g) => [g.title, g.rows.map((r) => r.name)])).toEqual([
    ['Current', ['main']],
    ['Recent', ['old']],
    ['Local', ['newer']],
    ['Remote', ['origin/main']],
  ]);
  expect(branchGroups([branch({ name: 'x' })]).map((g) => g.title)).toEqual(['Local']);
});

test('a branch row says its track, its time and the worktree that has it out', () => {
  expect(
    branchFacts(branch({ ahead: 2, time_text: '3 days ago', worktree: '/w/app-topic/' })),
  ).toBe('2↑ · 3 days ago · out in app-topic');
  expect(branchFacts(branch({}))).toBe('');
});

test('the head names its branch, or the commit of a detached HEAD', () => {
  const head: GitHead = { folder: '/w/app', branch: 'main', commit: '0123456' };
  expect(branchTitle(head)).toBe('main');
  expect(branchTitle({ ...head, branch: null })).toBe('Detached at 0123456');
  expect(branchTitle({ folder: '/w/app' })).toBe('No commit yet');
  // A repository that waits for a trust has no branch that the core read.
  expect(
    branchTitle({
      folder: '/w/app',
      trust: { path: '/w/app', common_dir: '/w/app/.git', reason: 'new' },
    }),
  ).toBe('—');
});

test('the prompt of a trust says why the core asks', () => {
  const ask: GitTrustAsk = { path: '/w/app', common_dir: '/w/app/.git', reason: 'new' };
  const first = trustPrompt(ask);
  expect(first.title).toBe('Do you trust this repository?');
  expect(first.lines).toEqual([
    'Git can run the hooks of this repository, and programs that its settings name.',
    'neohar runs git in this repository only after you trust it.',
    'Trust a repository only when you know where it comes from.',
  ]);
  expect(first.changed).toBeNull();
  const again = trustPrompt({
    ...ask,
    reason: 'changed',
    changed: ['core.fsmonitor', 'hooks/post-checkout'],
  });
  expect(again.title).toBe('The settings or the hooks of this repository changed');
  expect(again.lines[1]).toBe(
    'neohar runs git in this repository again only after you trust it again.',
  );
  expect(again.changed).toBe('Changed: core.fsmonitor, hooks/post-checkout');
  expect(trustPrompt({ ...ask, reason: 'changed' }).changed).toBeNull();
});

test('the labels of a commit are its branches, then its tags', () => {
  expect(
    commitLabels({
      hash: 'a',
      short: 'a',
      subject: 's',
      author: 'Ada',
      time: '2026-10-24T00:00:00.000Z',
      time_text: 'just now',
      branches: ['main', 'origin/main'],
      tags: ['v1.0'],
    }),
  ).toEqual(['main', 'origin/main', 'tag v1.0']);
});

test('a filter matches when every word is in a text, in any case', () => {
  expect(matches('', ['anything'])).toBe(true);
  expect(matches('git VIEW', ['feat/git-view', 'Claude'])).toBe(true);
  expect(matches('git claude', ['feat/git-view', 'Claude · working'])).toBe(true);
  expect(matches('codex', ['feat/git-view', null, undefined])).toBe(false);
});

test('the keys move between the items and stop at the ends', () => {
  expect(moveIndex(3, 0, 'ArrowDown')).toBe(1);
  expect(moveIndex(3, 2, 'ArrowDown')).toBe(2);
  expect(moveIndex(3, 0, 'ArrowUp')).toBe(0);
  expect(moveIndex(3, 1, 'End')).toBe(2);
  expect(moveIndex(3, 2, 'Home')).toBe(0);
  expect(moveIndex(3, 1, 'Enter')).toBeNull();
  expect(moveIndex(0, 0, 'ArrowDown')).toBeNull();
});

test('a path is the last part, and an absolute path is a path to add', () => {
  expect(lastPart('/w/app/.claude/worktrees/review')).toBe('review');
  expect(lastPart('/w/app/')).toBe('app');
  expect(isAbsolutePath(' /w/app')).toBe(true);
  expect(isAbsolutePath('app')).toBe(false);
});

test('the button of the remote fetches, pulls a branch that is behind, or waits', () => {
  const head: GitHead = { folder: '/w/app', remote: 'origin', upstream: 'origin/main' };
  expect(fetchButton(head)).toEqual({ kind: 'fetch', label: 'Fetch origin' });
  expect(fetchButton({ ...head, behind: 3 })).toEqual({ kind: 'pull', label: 'Pull origin 3↓' });
  expect(fetchButton({ ...head, behind: 3, ahead: 2 })).toEqual({
    kind: 'fetch',
    label: 'Fetch origin',
  });
  expect(fetchButton({ ...head, job: { kind: 'pull', job: 'J1' } })).toEqual({
    kind: 'busy',
    label: 'Pulling…',
  });
  expect(fetchButton({ folder: '/w/app' })).toBeNull();
});

test('a refusal of the core is a question only for agents, changes and another worktree', () => {
  expect(questionOf('confirm_required', 'Claude Code is working.', { kind: 'agents' })).toEqual({
    kind: 'agents',
    text: 'Claude Code is working.',
  });
  expect(
    questionOf('confirm_required', 'Bring them.', { kind: 'changes', files: 2, from: 'main' }),
  ).toEqual({ kind: 'changes', text: 'Bring them.', from: 'main' });
  expect(questionOf('conflict', 'Out.', { kind: 'worktree', worktree: '/w/app-topic' })).toEqual({
    kind: 'worktree',
    text: 'Out.',
    worktree: '/w/app-topic',
  });
  expect(questionOf('conflict', 'Diverged.', { kind: 'diverged' })).toBeNull();
  expect(questionOf('busy', 'Wait.', null)).toBeNull();
});

test('the rows of a diff are each hunk header and then its lines', () => {
  const line = (n: number) => ({
    kind: 'ctx' as const,
    old: n,
    new: n,
    text: { text: `line ${n}`, spans: [] },
  });
  const rows = diffRows({
    path: 'a.rs',
    status: 'modified',
    stats: { add: 0, del: 0 },
    truncated: false,
    hunks: [
      { header: '@@ -1,2 +1,2 @@', lines: [line(1), line(2)] },
      { header: '@@ -9 +9 @@', lines: [line(9)] },
    ],
  });
  expect(rows.map((row) => (row.kind === 'hunk' ? row.header : row.line.old))).toEqual([
    '@@ -1,2 +1,2 @@',
    1,
    2,
    '@@ -9 +9 @@',
    9,
  ]);
});

test('a list paints the rows on screen and a few more on each side, within the list', () => {
  expect(visibleRows(20_000, 0, 360, 18, 20)).toEqual({ start: 0, end: 41 });
  expect(visibleRows(20_000, 18_000, 360, 18, 20)).toEqual({ start: 980, end: 1041 });
  expect(visibleRows(30, 18_000, 360, 18, 20)).toEqual({ start: 30, end: 30 });
  expect(visibleRows(0, 0, 360, 18, 20)).toEqual({ start: 0, end: 0 });
});

test('a step goes to the next or the previous file and stops at the ends', () => {
  expect(stepIndex(0, -1, 1)).toBeNull();
  expect(stepIndex(3, -1, 1)).toBe(0);
  expect(stepIndex(3, -1, -1)).toBe(0);
  expect(stepIndex(3, 0, 1)).toBe(1);
  expect(stepIndex(3, 2, 1)).toBeNull();
  expect(stepIndex(3, 0, -1)).toBeNull();
  expect(stepOfKey('j')).toBe(1);
  expect(stepOfKey('k')).toBe(-1);
  expect(stepOfKey('J')).toBeNull();
});

test('the position of a file and the folder of a row', () => {
  expect(positionText(2, 23)).toBe('3 of 23');
  expect(positionText(-1, 23)).toBe('23 files');
  expect(folderText('crates/nh-core/src/')).toBe('crates/nh-core/src');
  expect(folderText('')).toBe('');
});

test('an agent that works is green, one that waits is amber, the others are quiet', () => {
  expect(agentTone('working')).toBe('live');
  expect(agentTone('starting')).toBe('live');
  expect(agentTone('waiting')).toBe('caution');
  expect(agentTone('idle')).toBe('quiet');
  expect(agentTone('unknown')).toBe('quiet');
});

test('a message of more than three lines folds', () => {
  expect(bodyFolds('one\ntwo\nthree')).toBe(false);
  expect(bodyFolds('one\ntwo\nthree\nfour')).toBe(true);
});

test('a group of agents takes the tone of the one that needs you most', () => {
  expect(agentsTone([])).toBeNull();
  expect(agentsTone([agent('idle'), agent('working')])).toBe('live');
  expect(agentsTone([agent('working'), agent('waiting')])).toBe('caution');
  expect(agentsTone([agent('exited')])).toBe('quiet');
});
