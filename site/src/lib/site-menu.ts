import { useEffect, useState } from 'react';
import { useRouter } from '@ossido-labs/ossido';

import { useStillPage } from './still-page.ts';

/**
 * Whether a header's menu of the site's sections is open. The page under it
 * stays still; another page, Escape, or the screen matching `wide` (where the
 * bar shows the sections itself) closes it.
 */
export function useSiteMenu(wide: string): [boolean, (open: boolean) => void] {
  const { pathname } = useRouter();
  const [open, setOpen] = useState(false);

  useEffect(() => setOpen(false), [pathname]);

  useStillPage(open);
  useEffect(() => {
    if (!open) return;
    const query = window.matchMedia(wide);
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    const onWide = () => query.matches && setOpen(false);
    window.addEventListener('keydown', onKey);
    query.addEventListener('change', onWide);
    return () => {
      window.removeEventListener('keydown', onKey);
      query.removeEventListener('change', onWide);
    };
  }, [open, wide]);

  return [open, setOpen];
}
