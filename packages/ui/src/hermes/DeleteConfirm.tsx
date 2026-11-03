// The question before a chat with Hermes is deleted. "Delete" calls `hermes.delete`: the chat
// closes, and Hermes deletes its session, so no client can resume it. "Cancel", Escape or a click
// beside the box keeps everything. The focus starts on Cancel, so Enter deletes nothing. It is the
// Alert Dialog of shadcn/ui, as the question before a close.

import type { HermesChatValue } from '@neohar/transport';
import { useState } from 'react';
import { useApp } from '../app/context';
import { useLayer } from '../app/layer';
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from '../components/ui/alert-dialog';
import { Button } from '../components/ui/button';

export function DeleteConfirm(props: { chat: HermesChatValue; onDone: () => void }) {
  const { transport, report } = useApp();
  const [busy, setBusy] = useState(false);
  useLayer(true);
  const remove = (): void => {
    if (busy) return;
    setBusy(true);
    transport.call('hermes.delete', { chat: props.chat.id }).catch(report).finally(props.onDone);
  };
  return (
    <AlertDialog
      open
      onOpenChange={(open) => {
        if (!open) props.onDone();
      }}
    >
      <AlertDialogContent
        onOverlayClick={props.onDone}
        className="top-[18vh] block w-[min(56ch,calc(100vw-32px))] max-w-none translate-y-0 rounded-(--r-lg) border-destructive p-4 text-foreground data-[size=default]:sm:max-w-none"
        onKeyDown={(event) => event.stopPropagation()}
      >
        <AlertDialogTitle className="mb-2 font-semibold [overflow-wrap:anywhere]">
          Delete the chat “{props.chat.title}”?
        </AlertDialogTitle>
        <AlertDialogDescription className="mb-3 text-base text-muted-foreground">
          Hermes deletes its session too. You cannot open it again.
          {props.chat.state === 'working' ? ' The turn that works stops.' : null}
        </AlertDialogDescription>
        <div className="flex justify-end gap-2">
          <AlertDialogCancel size="sm">Cancel</AlertDialogCancel>
          {/* Dark text on the red: white text on it has too little contrast. */}
          <Button
            size="sm"
            variant="destructive"
            className="bg-destructive font-semibold text-on-signal hover:bg-(--danger-hover) dark:bg-destructive"
            disabled={busy}
            onClick={remove}
          >
            Delete chat
          </Button>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
