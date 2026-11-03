// The History side of the Git view: the commits of `HEAD`, the newest first, in pages of 200
// (`git.log`), with a mark on each commit that a push would send. A pick shows the commit
// (`git.show`) in two columns: its message and its files on the left, and the diff of the picked
// file from the first parent on the right (`git.diff` with the commit). The newest commit and its
// first file are picked when nothing is, so the view never opens empty. A new `HEAD` reads the
// history again from the start.

import { type GitCommit, type GitLogResult, type GitShown, RpcError } from '@neohar/transport';
import {
  type KeyboardEvent,
  type MutableRefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { useApp } from '../app/context';
import { Button } from '../components/ui/button';
import { Input } from '../components/ui/input';
import { ScrollArea } from '../components/ui/scroll-area';
import { useLatest } from '../lib/hooks';
import { cn } from '../lib/utils';
import { Gutter } from '../shell/Gutter';
import { DiffPane, type Loaded } from './DiffPane';
import { FileList, LineCounts } from './FileList';
import { bodyFolds, commitLabels, matches, moveIndex, stepIndex } from './model';
import { SCROLL_LIST as LIST } from './scroll';

/** The labels that a commit row shows; the others are a count, and all are in its title. */
const ROW_LABELS = 1;

function errorText(failure: unknown, what: string): string {
  return failure instanceof RpcError ? failure.message : `${what} did not load.`;
}

/** A commit of the list: its subject, then its author, time and hash, with its labels after. */
function CommitRow(props: {
  commit: GitCommit;
  picked: boolean;
  focusable: boolean;
  onPick: () => void;
}) {
  const commit = props.commit;
  const labels = commitLabels(commit);
  const extra = labels.length - ROW_LABELS;
  return (
    <button
      type="button"
      className={cn('git-commit', { picked: props.picked })}
      data-hash={commit.hash}
      aria-pressed={props.picked}
      tabIndex={props.focusable ? 0 : -1}
      onClick={props.onPick}
    >
      <span
        className="git-commit-mark"
        data-unpushed={commit.unpushed === true}
        title={commit.unpushed ? 'Not pushed' : undefined}
      >
        {commit.unpushed ? <span className="visually-hidden">Not pushed</span> : null}
      </span>
      <span className="git-commit-subject">{commit.subject}</span>
      <span className="git-commit-meta">
        {commit.author} · {commit.time_text} · <span className="git-hash">{commit.short}</span>
      </span>
      {labels.length > 0 ? (
        <span className="git-labels" title={labels.join(', ')}>
          {labels.slice(0, ROW_LABELS).map((label) => (
            <span key={label} className="git-label">
              {label}
            </span>
          ))}
          {extra > 0 ? <span className="git-label-more">+{extra}</span> : null}
        </span>
      ) : null}
    </button>
  );
}

export function GitHistory(props: {
  /** The commit of `HEAD`. Another one reads the history again. */
  head: string | null;
  /** The worktree. Another one reads the history again. */
  subject: string | null;
  wrap: boolean;
  onWrap: (wrap: boolean) => void;
  /** The view puts the keys `j` and `k` through it. */
  stepper: MutableRefObject<((by: 1 | -1) => void) | null>;
}) {
  const { transport, report, windowId } = useApp();
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [more, setMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [filter, setFilter] = useState('');
  const [picked, setPicked] = useState<string | null>(null);
  const [shown, setShown] = useState<GitShown | { error: string } | null>(null);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [whole, setWhole] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  /** Grows with each new start, so that a page of an older start is dropped. */
  const generation = useRef(0);
  /** The picked commit now, for an answer that comes after the pick. */
  const pickedNow = useRef<string | null>(null);
  const choose = (hash: string | null): void => {
    pickedNow.current = hash;
    setPicked(hash);
  };

  const page = useCallback(
    (skip: number): void => {
      const at = generation.current;
      setLoading(true);
      transport
        .call('git.log', { window: windowId, skip })
        .then((result: GitLogResult) => {
          if (at !== generation.current) return;
          setCommits((before) => (skip === 0 ? result.commits : [...before, ...result.commits]));
          setMore(result.more);
          setFailed(null);
        })
        .catch((failure: unknown) => {
          if (at === generation.current) setFailed(errorText(failure, 'The history'));
        })
        .finally(() => {
          if (at === generation.current) setLoading(false);
        })
        .catch(report);
    },
    [transport, windowId, report],
  );

  const { subject, head } = props;
  useEffect(() => {
    generation.current += 1;
    setCommits([]);
    setMore(false);
    pickedNow.current = null;
    setPicked(null);
    setShown(null);
    setLoaded(null);
    if (subject) page(0);
  }, [subject, head, page]);

  const pickFile = (commit: string, file: string): void => {
    setLoaded({ file });
    transport
      .call('git.diff', { window: windowId, file, commit })
      .then((diff) => ({ diff }))
      .catch((failure: unknown) => ({ error: errorText(failure, 'The diff') }))
      .then((result) => {
        setLoaded((before) =>
          before?.file === file && pickedNow.current === commit ? { file, ...result } : before,
        );
      })
      .catch(report);
  };

  /** Picks a commit, and its first file when its files come. */
  const pick = (hash: string): void => {
    choose(hash);
    setShown(null);
    setLoaded(null);
    setWhole(false);
    transport
      .call('git.show', { window: windowId, commit: hash })
      .then((result) => {
        if (pickedNow.current !== hash) return;
        setShown(result);
        const first = result.files[0];
        if (first) pickFile(hash, first.path);
      })
      .catch((failure: unknown) => {
        if (pickedNow.current === hash) setShown({ error: errorText(failure, 'The commit') });
      })
      .catch(report);
  };

  const visible = commits.filter((commit) =>
    matches(filter, [commit.subject, commit.author, commit.short, ...commitLabels(commit)]),
  );

  // With no commit picked, the newest one that the filter keeps shows.
  const newest = visible[0]?.hash ?? null;
  const pickNow = useLatest(pick);
  useEffect(() => {
    if (pickedNow.current === null && newest !== null) pickNow.current(newest);
  }, [newest, pickNow]);

  const onListKey = (event: KeyboardEvent): void => {
    const rows = visible;
    const at = rows.findIndex((commit) => commit.hash === picked);
    const to = moveIndex(rows.length, at, event.key);
    if (to === null) return;
    event.preventDefault();
    const hash = rows[to]?.hash;
    if (hash === undefined) return;
    pick(hash);
    list.current?.querySelector<HTMLElement>(`[data-hash="${hash}"]`)?.focus();
  };

  const detail = shown && 'commit' in shown ? shown : null;
  const files = detail?.files ?? [];
  const fileAt = files.findIndex((row) => row.path === loaded?.file);
  const step = (by: 1 | -1): void => {
    const to = stepIndex(files.length, fileAt, by);
    const path = to === null ? undefined : files[to]?.path;
    if (path !== undefined && picked) pickFile(picked, path);
  };
  const stepper = props.stepper;
  useEffect(() => {
    stepper.current = step;
    return () => {
      stepper.current = null;
    };
  });

  return (
    <>
      <div className="git-side-body">
        <Input
          type="text"
          placeholder="Filter"
          aria-label="Filter the commits"
          className="h-auto flex-none rounded-sm px-2 py-0.5 text-sm/5 shadow-none md:text-sm/5"
          value={filter}
          onChange={(event) => setFilter(event.currentTarget.value)}
        />
        {failed ? (
          <p className="git-error" role="alert">
            {failed}
          </p>
        ) : null}
        {visible.length > 0 ? (
          <ScrollArea className={LIST}>
            <ul className="git-list" aria-label="Commits" ref={list} onKeyDown={onListKey}>
              {visible.map((commit) => (
                <li key={commit.hash}>
                  <CommitRow
                    commit={commit}
                    picked={picked === commit.hash}
                    focusable={picked === commit.hash || (picked === null && commit === visible[0])}
                    onPick={() => pick(commit.hash)}
                  />
                </li>
              ))}
            </ul>
            {more ? (
              <Button
                variant="ghost"
                size="xs"
                className="self-start text-sm font-normal text-muted-foreground"
                disabled={loading}
                onClick={() => page(commits.length)}
              >
                {loading ? 'Loading…' : 'Show more commits'}
              </Button>
            ) : null}
          </ScrollArea>
        ) : (
          <p className="git-empty">
            {loading ? 'Loading…' : filter ? 'No commit matches.' : 'No commit yet.'}
          </p>
        )}
      </div>
      <div className="git-detail git-detail-commit">
        {detail ? (
          <div className="git-commit-detail">
            <header className="git-commit-head">
              <h2 className="git-commit-title">{detail.commit.subject}</h2>
              <p className="git-commit-meta">
                {detail.commit.author} · {detail.commit.time_text} ·{' '}
                <span className="git-hash">{detail.commit.short}</span>
                {detail.parents.length > 1 ? <> · merge of {detail.parents.join(', ')}</> : null}
              </p>
              {detail.body ? (
                <>
                  <pre className={cn('git-commit-body', { folded: !whole })}>{detail.body}</pre>
                  {bodyFolds(detail.body) ? (
                    <Button
                      variant="link"
                      size="xs"
                      className="h-auto self-start p-0 text-(length:--size-small) font-normal text-muted-foreground"
                      aria-expanded={whole}
                      onClick={() => setWhole(!whole)}
                    >
                      {whole ? 'Show less' : 'Show the whole message'}
                    </Button>
                  ) : null}
                </>
              ) : null}
            </header>
            <div className="git-commit-files">
              <p className="git-commit-files-head">
                {detail.truncated ? 'The first 1,000 files' : `${files.length} files`}
                <LineCounts add={detail.stats.add} del={detail.stats.del} />
              </p>
              <FileList
                rows={files}
                picked={loaded?.file ?? null}
                onPick={(path) => pickFile(picked ?? detail.commit.hash, path)}
                label="Files of the commit"
              />
            </div>
            <Gutter column="gitFiles" direction={1} label="Width of the files of the commit" />
            <div className="git-commit-diff">
              <DiffPane
                loaded={loaded}
                empty={files.length === 0 ? 'The commit changes no file.' : 'Loading…'}
                steps={{ at: fileAt, count: files.length, step }}
                wrap={props.wrap}
                onWrap={props.onWrap}
              />
            </div>
          </div>
        ) : (
          <p className={cn('git-detail-empty', shown ? 'git-error' : 'git-empty')} role="status">
            {shown && 'error' in shown
              ? shown.error
              : picked
                ? 'Loading…'
                : loading
                  ? 'Loading the history…'
                  : 'No commit to show.'}
          </p>
        )}
      </div>
    </>
  );
}
