import type { JSX } from 'react';
import { Link } from '@ossido-labs/ossido';

// Rendered inside the root layout whenever no route matches.
export default function NotFound(): JSX.Element {
  return (
    <main data-testid="not-found" className="mx-auto max-w-xl px-page py-32 text-center">
      <title>Not found · OxIDE</title>
      <h1 className="text-3xl font-semibold text-ox-text">Page not found</h1>
      <p className="mt-3 text-ox-dim">There's no page at this address.</p>
      <div className="mt-6 flex justify-center gap-5 text-ox-link">
        <Link href="/" className="hover:underline">
          Home
        </Link>
        <Link href="/docs" className="hover:underline">
          Documentation
        </Link>
      </div>
    </main>
  );
}
