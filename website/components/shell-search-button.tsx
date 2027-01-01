'use client';

// A button that opens the search dialog, for server components (the 404
// page) that can't hold a click handler themselves.
import type { ReactNode } from 'react';
import { openSearch } from './events';

export default function SearchButton({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <button type="button" className={className} onClick={openSearch}>
      {children}
    </button>
  );
}
