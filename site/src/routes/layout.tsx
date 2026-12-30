import type { JSX } from 'react';
import { OssidoScripts, useRouter } from '@ossido-labs/ossido';
import type { OssidoLayoutProps } from '@ossido-labs/ossido';

import { SiteHeader } from '../components/SiteHeader.tsx';
import { SiteFooter } from '../components/SiteFooter.tsx';
import { THEME_SCRIPT } from '../lib/docs-theme.ts';

import '../styles/global.css';

export default function RootLayout({ children }: OssidoLayoutProps): JSX.Element {
  // The documentation has a frame of its own (docs/layout.tsx), as RustRover's.
  const docs = useRouter().pathname.startsWith('/docs');
  return (
    <html lang="en">
      <head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
        <meta name="theme-color" content="#121314" />
        <link rel="icon" type="image/png" sizes="32x32" href="/favicon-32.png" />
        <link rel="apple-touch-icon" href="/apple-touch-icon.png" />
        <meta property="og:site_name" content="OxIDE" />
        <script dangerouslySetInnerHTML={{ __html: THEME_SCRIPT }} />
      </head>
      <body className="flex min-h-screen flex-col">
        <a
          href="#content"
          className="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:z-50 focus:rounded-md focus:bg-ox-action focus:px-3 focus:py-2 focus:text-white"
        >
          Skip to content
        </a>
        {!docs && <SiteHeader />}
        <div id="content" className="flex-1">
          {children}
        </div>
        {!docs && <SiteFooter />}
        <OssidoScripts />
      </body>
    </html>
  );
}
