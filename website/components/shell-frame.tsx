'use client';

// The frame around every page: the sidebar, and the page area with the top
// bar over the page. It holds whether the sidebar is open as a drawer,
// which only happens below 1024px.
import { usePathname } from 'next/navigation';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type { Heading } from '@/lib/types';
import { SEARCH_EVENT } from './events';
import Sidebar from './Sidebar';
import TopBar from './TopBar';

/** The width from which the sidebar stays in place. */
const WIDE = '(min-width: 1024px)';

type Props = {
  version: string;
  outlines: Record<string, Heading[]>;
  /** The page itself and the footer. */
  children: ReactNode;
};

export default function ShellFrame({ version, outlines, children }: Props) {
  const [open, setOpen] = useState(false);
  const menuButtonRef = useRef<HTMLButtonElement>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const wasOpen = useRef(false);
  const pathname = usePathname();

  const close = useCallback(() => setOpen(false), []);
  const toggle = useCallback(() => setOpen((isOpen) => !isOpen), []);

  // A new page closes the drawer (Back and Forward too, not only its links).
  useEffect(() => {
    setOpen(false);
  }, [pathname]);

  // Search opens over the page, not over the drawer.
  useEffect(() => {
    window.addEventListener(SEARCH_EVENT, close);
    return () => window.removeEventListener(SEARCH_EVENT, close);
  }, [close]);

  // While open: Esc, a new #section, or the window growing wide close it.
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close();
    };
    const wide = window.matchMedia(WIDE);
    const onWide = () => {
      if (wide.matches) close();
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('hashchange', close);
    wide.addEventListener('change', onWide);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('hashchange', close);
      wide.removeEventListener('change', onWide);
    };
  }, [open, close]);

  // Focus goes into the drawer as it opens, and back to the menu button as
  // it closes, so keyboard users stay where they were.
  useEffect(() => {
    if (open) closeButtonRef.current?.focus();
    else if (wasOpen.current) menuButtonRef.current?.focus({ preventScroll: true });
    wasOpen.current = open;
  }, [open]);

  // The open drawer is modal: the page behind it is inert (no focus, no
  // clicks, hidden from screen readers), and globals.css stops it scrolling.
  return (
    <div className="shell" data-drawer={open ? 'open' : 'closed'}>
      <Sidebar
        version={version}
        outlines={outlines}
        open={open}
        onClose={close}
        closeButtonRef={closeButtonRef}
      />
      <div className="shell-backdrop" aria-hidden="true" onClick={close} />
      <div className="shell-page" inert={open}>
        <TopBar menuOpen={open} onMenu={toggle} menuButtonRef={menuButtonRef} />
        {children}
      </div>
    </div>
  );
}
