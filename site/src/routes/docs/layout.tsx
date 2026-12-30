import { useState, type JSX } from 'react';
import type { OssidoLayoutProps } from '@ossido-labs/ossido';

import { DocsHeader } from '../../components/docs/DocsHeader.tsx';
import { SidebarContext } from '../../components/docs/SidebarContext.tsx';

/** The documentation's own frame, as RustRover's: its bar, then the page. */
export default function DocsLayout({ children }: OssidoLayoutProps): JSX.Element {
  const [open, setOpen] = useState(false);
  return (
    <SidebarContext.Provider value={{ open, setOpen }}>
      <div className="docs min-h-screen">
        <DocsHeader />
        {children}
      </div>
    </SidebarContext.Provider>
  );
}
