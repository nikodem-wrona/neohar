// The field of a prompt with its toolbar, as one card: the text grows with its lines, and the
// toolbar under it holds the settings of the next turn, the state of the turn, and one button
// that sends, or stops the turn when the field is empty. Images come from the picker of the
// toolbar or from a paste, and show over the text until the prompt goes.

import { ArrowUp, ImagePlus, Square, X } from 'lucide-react';
import {
  type ClipboardEvent,
  type KeyboardEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
} from 'react';
import { Button } from '../components/ui/button';
import { Textarea } from '../components/ui/textarea';
import { Tip } from '../shell/Tip';
import { type Attachment, IMAGE_TYPES, imageFiles } from './attach';

/** The tallest field, in pixels; a longer text scrolls inside it. */
const MAX_HEIGHT = 240;

export function Composer(props: {
  id: string;
  value: string;
  onChange: (text: string) => void;
  onSend: () => void;
  placeholder: string;
  /** The turn can stop: the button stops it while the field is empty, and so does Escape. */
  onStop?: (() => void) | undefined;
  busy?: boolean;
  /** The controls on the left of the toolbar. */
  tools?: ReactNode;
  /** The state of the turn or a note, on the right of the toolbar. */
  status?: ReactNode;
  autoFocus?: boolean;
  /**
   * A key in the empty field, before it types: true when it was used. A digit answers the
   * approval that waits.
   */
  onEmptyKey?: ((key: string) => boolean) | undefined;
  /** The images that go with the prompt. Without `onAttach`, the field takes no image. */
  attachments?: Attachment[];
  onAttach?: (files: File[]) => void;
  onRemove?: (key: string) => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const attachments = props.attachments ?? [];
  const empty = props.value.trim() === '' && attachments.length === 0;
  const stop = props.onStop && empty ? props.onStop : null;

  // The field grows with its text, up to MAX_HEIGHT.
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    element.style.height = 'auto';
    element.style.height = `${Math.min(element.scrollHeight, MAX_HEIGHT)}px`;
  }, [props.value]);

  useLayoutEffect(() => {
    if (props.autoFocus) field.current?.focus();
  }, [props.autoFocus]);

  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>): void => {
    event.stopPropagation();
    const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
    if (plain && props.value === '' && props.onEmptyKey?.(event.key)) {
      event.preventDefault();
      return;
    }
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (!empty && !props.busy) props.onSend();
    } else if (event.key === 'Escape' && stop) {
      event.preventDefault();
      stop();
    }
  };

  // A pasted image goes with the prompt; pasted text goes in the field as usual.
  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>): void => {
    if (!props.onAttach) return;
    const files = imageFiles(event.clipboardData.files);
    if (files.length === 0) return;
    event.preventDefault();
    props.onAttach(files);
  };

  return (
    <form
      className="hm-composer"
      aria-label="Prompt"
      onSubmit={(event) => {
        event.preventDefault();
        if (stop) stop();
        else if (!empty && !props.busy) props.onSend();
      }}
      onClick={(event) => {
        // A click on the empty part of the card puts the caret in the field.
        if (event.target === event.currentTarget) field.current?.focus();
      }}
    >
      {attachments.length > 0 ? (
        <ul className="hm-attachments" aria-label="Images of the prompt">
          {attachments.map((attachment, index) => (
            <li key={attachment.key} className="hm-attachment">
              <img src={attachment.src} alt={`Image ${index + 1}`} />
              <Button
                type="button"
                variant="secondary"
                size="icon-xs"
                className="hm-attachment-remove"
                aria-label={`Remove image ${index + 1}`}
                onClick={() => props.onRemove?.(attachment.key)}
              >
                <X />
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <label className="sr-only" htmlFor={props.id}>
        Prompt for Hermes
      </label>
      <Textarea
        id={props.id}
        ref={field}
        className="hm-field min-h-0 resize-none rounded-none border-0 bg-transparent px-3 pt-3 pb-1 text-[14px] leading-5 shadow-none focus-visible:border-0 focus-visible:ring-0 md:text-[14px] dark:bg-transparent"
        rows={1}
        placeholder={props.placeholder}
        value={props.value}
        onKeyDown={onKey}
        onPaste={onPaste}
        onChange={(event) => props.onChange(event.currentTarget.value)}
      />
      <div className="hm-toolbar">
        {props.onAttach ? (
          <>
            <input
              ref={picker}
              type="file"
              accept={IMAGE_TYPES}
              multiple
              hidden
              onChange={(event) => {
                props.onAttach?.(imageFiles(event.currentTarget.files));
                event.currentTarget.value = '';
              }}
            />
            <Tip text={'Attach images\nOr paste one in the field'} side="top">
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                className="text-(--text-dim)"
                aria-label="Attach images"
                onClick={() => picker.current?.click()}
              >
                <ImagePlus />
              </Button>
            </Tip>
          </>
        ) : null}
        {props.tools}
        <span className="hm-toolbar-status">{props.status}</span>
        {stop ? (
          <Tip text="Stop the turn (Esc)" side="top">
            <Button type="submit" size="icon-sm" variant="outline" aria-label="Stop the turn">
              <Square className="size-3 fill-current" />
            </Button>
          </Tip>
        ) : (
          <Tip text={'Send (Enter)\nNew line (Shift+Enter)'} side="top">
            <Button
              type="submit"
              size="icon-sm"
              aria-label="Send"
              disabled={empty || props.busy === true}
            >
              <ArrowUp />
            </Button>
          </Tip>
        )}
      </div>
    </form>
  );
}
