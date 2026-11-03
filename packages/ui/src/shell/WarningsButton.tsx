// The button of the warnings in the command line: an exclamation mark and the count of the notes of
// the doctor (`health.warnings`), in the order of the core. It is there only when the core has a
// note. A click opens a dialog with each note and the hint that the core gives. The notes stay in
// the dialog until the core removes them: the dialog has no control that removes a note.

import { CircleAlert, TriangleAlert, X } from 'lucide-react';
import { useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import { Dialog, DialogClose, DialogContent, DialogTitle } from '../components/ui/dialog';
import { useSelect } from '../lib/hooks';
import { Tip } from './Tip';

export function WarningsButton() {
  const { stores } = useApp();
  const warnings = useSelect(stores.health, (state) => state.byKey['_']?.warnings ?? NONE);
  const [open, setOpen] = useState(false);
  const shown = open && warnings.length > 0;
  useLayer(shown);
  if (warnings.length === 0) return null;
  const label = `${warnings.length} ${warnings.length === 1 ? 'warning' : 'warnings'}`;
  return (
    <>
      <Tip text={`Show the ${label}`} hidden={shown}>
        <Button
          variant="ghost"
          className="warnings-button h-7 gap-1 rounded-(--r-sm) px-(--s2) py-0 text-[length:inherit] font-semibold text-(--caution) hover:bg-(--bg-hover) hover:text-(--caution) dark:hover:bg-(--bg-hover) in-[.phone]:min-h-9"
          aria-label={`Show the ${label}`}
          aria-haspopup="dialog"
          aria-expanded={shown}
          onClick={() => setOpen(true)}
        >
          <CircleAlert className="size-4" aria-hidden="true" />
          <span>{warnings.length}</span>
        </Button>
      </Tip>
      <Dialog open={shown} onOpenChange={setOpen}>
        <DialogContent
          className="warnings-dialog flex max-h-[calc(92vh-16px)] w-[min(68ch,calc(100vw-32px))] max-w-none flex-col gap-0 overflow-hidden p-0 sm:max-w-none"
          showCloseButton={false}
          aria-describedby={undefined}
          // The keys of the dialog do not reach the pane under it.
          onKeyDown={(event) => event.stopPropagation()}
        >
          <header className="flex flex-none items-center justify-between gap-(--s2) border-b border-(--hairline) py-(--s2) pr-(--s2) pl-(--s4)">
            <DialogTitle className="[font:var(--t-title)] text-foreground">{label}</DialogTitle>
            <DialogClose asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                className="text-muted-foreground hover:bg-(--bg-hover) hover:text-foreground dark:hover:bg-(--bg-hover)"
                aria-label="Close"
              >
                <X className="size-4" aria-hidden="true" />
              </Button>
            </DialogClose>
          </header>
          <ul className="m-0 min-h-0 list-none divide-y divide-(--hairline) overflow-auto p-0">
            {warnings.map((warning) => (
              <li
                key={warning.id}
                className="warning grid grid-cols-[auto_minmax(0,1fr)] gap-x-(--s3) gap-y-1 px-(--s4) py-(--s3) leading-[1.45] select-text"
                data-warning={warning.id}
              >
                {/* The icon stands on the first line of the text. */}
                <TriangleAlert
                  className="row-span-2 mt-[0.15em] size-4 text-(--caution)"
                  aria-hidden="true"
                />
                <span className="text-foreground [overflow-wrap:anywhere]">{warning.text}</span>
                {warning.hint ? (
                  <span className="warning-hint col-start-2 text-muted-foreground">
                    {warning.hint}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** One empty list, so that the selector gives the same value while the core has no note. */
const NONE: readonly never[] = [];
