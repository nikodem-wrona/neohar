// The Changes side of the Git view: the changed files of the worktree from `HEAD`
// (`git_changes:<window>`), with a filter, and the diff of the picked file (`git.diff`). The first
// file is picked when none is, so the diff shows when the view opens. The diff loads again when
// the stamp of its row changes. The view is read-only.

import { type ChangeRow, RpcError } from '@neohar/transport';
import { type MutableRefObject, useCallback, useEffect, useState } from 'react';
import { useApp } from '../app/context';
import { Input } from '../components/ui/input';
import { useLatest } from '../lib/hooks';
import { DiffPane, type Loaded } from './DiffPane';
import { FileList } from './FileList';
import { matches, stepIndex } from './model';

function errorText(failure: unknown): string {
  return failure instanceof RpcError ? failure.message : 'The diff did not load.';
}

export function GitChanges(props: {
  rows: ChangeRow[];
  /** What the rows compare: the worktree. Another one starts the list again. */
  subject: string | null;
  truncated: boolean;
  counted: boolean;
  wrap: boolean;
  onWrap: (wrap: boolean) => void;
  /** The view puts the keys `j` and `k` through it. */
  stepper: MutableRefObject<((by: 1 | -1) => void) | null>;
}) {
  const { transport, report, windowId } = useApp();
  const [filter, setFilter] = useState('');
  const [picked, setPicked] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<(Loaded & { stamp: number }) | null>(null);
  const subject = useLatest(props.subject);

  const shown = props.rows.filter((row) => matches(filter, [row.path, row.old_path]));
  const pickedRow = props.rows.find((row) => row.path === picked);

  // A new subject starts the list again, in the render where it comes, before any effect loads
  // the picked file of the old one.
  const [seen, setSeen] = useState(props.subject);
  if (seen !== props.subject) {
    setSeen(props.subject);
    setPicked(null);
    setLoaded(null);
  }

  const load = useCallback(
    (path: string, stamp: number): void => {
      const asked = subject.current;
      setLoaded({ file: path, stamp });
      transport
        .call('git.diff', { window: windowId, file: path })
        .then((diff) => ({ diff }))
        .catch((failure: unknown) => ({ error: errorText(failure) }))
        .then((result) => {
          // A diff of another file, of an older stamp or of another worktree is dropped.
          setLoaded((before) =>
            before?.file === path && before.stamp === stamp && subject.current === asked
              ? { file: path, stamp, ...result }
              : before,
          );
        })
        .catch(report);
    },
    [transport, windowId, report, subject],
  );

  // With no file picked, the first one shows. The picked file that is gone closes. A picked file
  // whose stamp changed loads again.
  const first = shown[0]?.path ?? null;
  useEffect(() => {
    if (picked === null) {
      if (first !== null) setPicked(first);
      return;
    }
    if (!pickedRow) {
      setPicked(null);
      setLoaded(null);
      return;
    }
    if (loaded?.file !== picked || loaded.stamp !== pickedRow.stamp) load(picked, pickedRow.stamp);
  }, [picked, pickedRow, first, loaded, load]);

  const at = shown.findIndex((row) => row.path === picked);
  const step = (by: 1 | -1): void => {
    const to = stepIndex(shown.length, at, by);
    const path = to === null ? undefined : shown[to]?.path;
    if (path !== undefined) setPicked(path);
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
          aria-label="Filter the changed files"
          className="h-auto flex-none rounded-sm px-2 py-0.5 text-sm/5 shadow-none md:text-sm/5"
          value={filter}
          onChange={(event) => setFilter(event.currentTarget.value)}
        />
        {props.truncated ? <p className="git-note">The list shows the first 1,000 files.</p> : null}
        {shown.length > 0 ? (
          <FileList rows={shown} picked={picked} onPick={setPicked} label="Changed files" />
        ) : (
          <p className="git-empty">
            {props.counted ? (filter ? 'No file matches.' : 'No changes.') : 'Counting…'}
          </p>
        )}
      </div>
      <div className="git-detail">
        <DiffPane
          loaded={loaded}
          binary={pickedRow?.binary ?? false}
          empty={
            !props.counted
              ? 'Counting the changes…'
              : props.rows.length === 0
                ? 'The worktree has no changes since the last commit.'
                : 'No file matches the filter.'
          }
          steps={{ at, count: shown.length, step }}
          wrap={props.wrap}
          onWrap={props.onWrap}
        />
      </div>
    </>
  );
}
