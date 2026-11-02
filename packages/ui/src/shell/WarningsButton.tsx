// The button of the warnings in the command line: an exclamation mark and the count of the notes of
// the doctor (`health.warnings`), in the order of the core. It is there only when the core has a
// note. A click opens a dialog with each note and the hint that the core gives. The notes stay in
// the dialog until the core removes them: the dialog has no control that removes a note.

import { CircleAlert } from 'lucide-react';
import { useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import { Dialog, DialogContent, DialogTitle } from '../components/ui/dialog';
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
          className="warnings-dialog flex max-h-[calc(92vh-16px)] w-[min(80ch,calc(100vw-32px))] max-w-none flex-col gap-(--s3) p-(--s4) sm:max-w-none"
          aria-describedby={undefined}
          // The keys of the dialog do not reach the pane under it.
          onKeyDown={(event) => event.stopPropagation()}
        >
          <DialogTitle className="dialog-title text-sm">{label}</DialogTitle>
          <ul className="flex min-h-0 flex-col gap-(--s2) overflow-auto">
            {warnings.map((warning) => (
              <li
                key={warning.id}
                className="warning flex flex-col gap-1 rounded-(--r-sm) bg-(--bg-raised) px-(--s3) py-(--s2) shadow-[inset_2px_0_0_var(--caution)] select-text"
                data-warning={warning.id}
              >
                <span className="text-foreground">{warning.text}</span>
                {warning.hint ? (
                  <span className="warning-hint text-muted-foreground">{warning.hint}</span>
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
