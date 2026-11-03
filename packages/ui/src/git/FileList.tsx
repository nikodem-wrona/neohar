// A list of changed files in the Git view: the changes of the worktree, or the files of a commit.
// A row shows the name of the file first and its folder after it, so that a long folder ends in an
// ellipsis and the name stays whole. The arrow keys move the pick, as in the other lists.

import type { ChangeRow } from '@neohar/transport';
import { type KeyboardEvent, useRef } from 'react';
import { ScrollArea } from '../components/ui/scroll-area';
import { statusLetter, statusWord } from '../changes/model';
import { cn } from '../lib/utils';
import { folderText, moveIndex } from './model';
import { SCROLL_LIST } from './scroll';

/** The added and deleted lines of a file, or "binary". */
export function LineCounts(props: { add: number; del: number; binary?: boolean | undefined }) {
  return (
    <span className="git-lines">
      {props.binary ? (
        <span className="changes-binary">binary</span>
      ) : (
        <>
          <span className="add">+{props.add}</span> <span className="del">−{props.del}</span>
        </>
      )}
    </span>
  );
}

export function FileList(props: {
  rows: readonly ChangeRow[];
  picked: string | null;
  onPick: (path: string) => void;
  label: string;
  className?: string;
}) {
  const list = useRef<HTMLUListElement>(null);
  const { rows, picked } = props;

  const onKey = (event: KeyboardEvent): void => {
    const at = rows.findIndex((row) => row.path === picked);
    const to = moveIndex(rows.length, at, event.key);
    if (to === null) return;
    event.preventDefault();
    const path = rows[to]?.path;
    if (path === undefined) return;
    props.onPick(path);
    list.current?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`)?.focus();
  };

  return (
    <ScrollArea className={cn(SCROLL_LIST, props.className)}>
      <ul className="git-list" aria-label={props.label} ref={list} onKeyDown={onKey}>
        {rows.map((row) => {
          const on = picked === row.path;
          const folder = folderText(row.dir);
          return (
            <li key={row.path}>
              <button
                type="button"
                className={cn('git-file', { picked: on })}
                data-path={row.path}
                aria-pressed={on}
                tabIndex={on || (picked === null && row === rows[0]) ? 0 : -1}
                title={row.old_path ? `${row.old_path} → ${row.path}` : row.path}
                onClick={() => props.onPick(row.path)}
              >
                <span
                  className="changes-status"
                  data-status={row.status}
                  title={statusWord(row.status)}
                >
                  <span aria-hidden="true">{statusLetter(row.status)}</span>
                  <span className="visually-hidden">{statusWord(row.status)}</span>
                </span>
                <span className="git-file-path">
                  <span className="git-file-name">{row.name}</span>
                  {folder ? <span className="git-file-dir">{folder}</span> : null}
                </span>
                <LineCounts add={row.add} del={row.del} binary={row.binary} />
              </button>
            </li>
          );
        })}
      </ul>
    </ScrollArea>
  );
}
