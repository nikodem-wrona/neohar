// The images that wait in the field of a prompt. A file of the picker or of a paste becomes a data
// URL: the page shows it, and `hermes.prompt` sends it. The core reads the type from the bytes,
// checks the size, and refuses what is not an image. An image of a prompt that waited is already in
// the blob store, so it goes back by its hash.

import type { HermesImageInput, Transport } from '@neohar/transport';
import { useCallback, useRef, useState } from 'react';

/** The types that the picker offers. The core accepts the same. */
export const IMAGE_TYPES = 'image/png,image/jpeg,image/gif,image/webp';

export interface Attachment {
  key: string;
  /** The address for an `<img>`. */
  src: string;
  image: HermesImageInput;
}

/** The image files of a paste or of the picker. */
export function imageFiles(files: FileList | null | undefined): File[] {
  return Array.from(files ?? []).filter((file) => file.type.startsWith('image/'));
}

function dataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') resolve(reader.result);
      else reject(new Error(`cannot read ${file.name}`));
    };
    reader.onerror = () => reject(reader.error ?? new Error(`cannot read ${file.name}`));
    reader.readAsDataURL(file);
  });
}

export function useAttachments(transport: Transport, report: (failure: unknown) => void) {
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const next = useRef(0);
  const key = (): string => `a${(next.current += 1)}`;

  const add = useCallback(
    (files: File[]): void => {
      if (files.length === 0) return;
      Promise.all(files.map(dataUrl))
        .then((urls) => {
          setAttachments((current) => [
            ...current,
            ...urls.map((url) => ({ key: key(), src: url, image: { data: url } })),
          ]);
        })
        .catch(report);
    },
    [report],
  );

  /** Puts back the images of a prompt that waited, by their hashes. */
  const addHashes = useCallback(
    (hashes: string[]): void => {
      setAttachments((current) => [
        ...current,
        ...hashes.map((hash) => ({
          key: key(),
          src: transport.blobUrl(hash),
          image: { hash },
        })),
      ]);
    },
    [transport],
  );

  const remove = useCallback((which: string): void => {
    setAttachments((current) => current.filter((attachment) => attachment.key !== which));
  }, []);

  const clear = useCallback((): void => setAttachments([]), []);

  return { attachments, add, addHashes, remove, clear };
}
