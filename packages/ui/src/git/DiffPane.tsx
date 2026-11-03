// The diff side of the Git view: the diff of one file, with its path and its lines, as the core
// makes it (`git.diff`, at most 20,000 lines). The view loads it; this part only paints what it
// has. The bar over the lines goes to the file before or after (also `k` and `j`), wraps the long
// lines and copies the path.

import type { FileDiff } from '@neohar/transport';
import { ChevronDown, ChevronUp, Copy, WrapText } from 'lucide-react';
import { useApp } from '../app/context';
import { Button } from '../components/ui/button';
import { Toggle } from '../components/ui/toggle';
import { writeClipboard } from '../input/clipboard';
import { LineCounts } from './FileList';
import { diffRowCount, folderText, lastPart, positionText, WRAP_MAX_ROWS } from './model';
import { VirtualDiff } from './VirtualDiff';

/** A diff that the view loaded, or the reason that it did not load. */
export interface Loaded {
  /** The file of the diff. */
  file: string;
  diff?: FileDiff;
  error?: string;
}

/** Where the file of the diff is among the files of its list, and how to go to the next one. */
export interface DiffSteps {
  /** The index of the file in the list, or -1. */
  at: number;
  count: number;
  step: (by: 1 | -1) => void;
}

const ICON = 'size-7 min-w-7 text-muted-foreground hover:text-foreground';

export function DiffPane(props: {
  loaded: Loaded | null;
  binary?: boolean;
  empty: string;
  steps?: DiffSteps;
  wrap: boolean;
  onWrap: (wrap: boolean) => void;
}) {
  const { toasts, report } = useApp();
  const loaded = props.loaded;
  if (!loaded) return <p className="git-empty git-detail-empty">{props.empty}</p>;
  const diff = loaded.diff;
  const steps = props.steps;
  const name = lastPart(loaded.file);
  const folder = folderText(loaded.file.slice(0, loaded.file.length - name.length));
  const long = diff ? diffRowCount(diff) > WRAP_MAX_ROWS : false;

  const copy = (): void => {
    writeClipboard(Promise.resolve(loaded.file))
      .then(() => toasts.show({ title: 'Path copied', tone: 'ok' }))
      .catch(report);
  };

  return (
    <div className="git-diff">
      <header className="git-diff-head">
        <span className="git-diff-path" title={loaded.file}>
          <span className="git-file-name">{name}</span>
          {folder ? <span className="git-file-dir">{folder}</span> : null}
        </span>
        {diff ? <LineCounts add={diff.stats.add} del={diff.stats.del} /> : null}
        <span className="git-spacer" />
        {steps && steps.count > 1 ? (
          <span className="git-steps">
            <Button
              variant="ghost"
              size="icon"
              className={ICON}
              aria-label="The file before (k)"
              title="The file before (k)"
              disabled={steps.at <= 0}
              onClick={() => steps.step(-1)}
            >
              <ChevronUp className="size-3.5" />
            </Button>
            <span className="git-steps-text">{positionText(steps.at, steps.count)}</span>
            <Button
              variant="ghost"
              size="icon"
              className={ICON}
              aria-label="The next file (j)"
              title="The next file (j)"
              disabled={steps.at >= steps.count - 1}
              onClick={() => steps.step(1)}
            >
              <ChevronDown className="size-3.5" />
            </Button>
          </span>
        ) : null}
        <Toggle
          size="sm"
          className={`${ICON} data-[state=on]:text-foreground`}
          aria-label="Wrap the long lines"
          title={long ? 'A diff of more than 4,000 lines does not wrap' : 'Wrap the long lines'}
          pressed={props.wrap && !long}
          disabled={long}
          onPressedChange={props.onWrap}
        >
          <WrapText className="size-3.5" />
        </Toggle>
        <Button
          variant="ghost"
          size="icon"
          className={ICON}
          aria-label="Copy the path"
          title="Copy the path"
          onClick={copy}
        >
          <Copy className="size-3.5" />
        </Button>
      </header>
      {diff ? (
        diff.hunks.length > 0 ? (
          <>
            {diff.truncated ? (
              <p className="git-note">The diff of this file is cut at 20,000 lines.</p>
            ) : null}
            <VirtualDiff file={diff} label={`Diff of ${loaded.file}`} wrap={props.wrap && !long} />
          </>
        ) : (
          <p className="git-empty">
            {props.binary ? 'A binary file has no lines to show.' : 'No lines to show.'}
          </p>
        )
      ) : (
        <p className={loaded.error ? 'git-error' : 'git-empty'} role="status">
          {loaded.error ?? 'Loading…'}
        </p>
      )}
    </div>
  );
}
