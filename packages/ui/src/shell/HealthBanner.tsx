// The banner for what is wrong with the core itself. A degraded store is a persistent
// banner: the commands that write are disabled, and the palette says why. The notes of the doctor
// are not banners: the exclamation mark of the command line opens them (`WarningsButton.tsx`).

import { useApp } from '../app/context';
import { Alert } from '../components/ui/alert';
import { useSelect } from '../lib/hooks';
import { cn } from '../lib/utils';
import { BANNER } from './banner';

export function HealthBanner() {
  const { stores } = useApp();
  const health = useSelect(stores.health, (state) => state.byKey['_']);
  const storage = health?.storage;
  const degraded = storage?.state === 'degraded' ? storage : undefined;
  return degraded ? (
    <Alert
      className={cn('banner-storage', BANNER, 'bg-destructive font-semibold text-on-signal')}
      role="alert"
    >
      Storage is degraded: {degraded.reason}. Changes are not saved.
    </Alert>
  ) : null;
}
