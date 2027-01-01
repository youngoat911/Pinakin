'use client';

// Makes every link to a section of the page you're on scroll there, each
// time it's clicked: the top bar's Download, the sidebar's sections, "On
// this page" and links within the docs. See scrollToHash.
import { useEffect } from 'react';
import { scrollToHash } from './events';

export default function HashLinks() {
  useEffect(() => {
    // In the capture phase, before next/link's own click handler, which
    // skips a click whose default is already prevented.
    const onClick = (event: MouseEvent) => {
      if (event.defaultPrevented || event.button !== 0) return;
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
      if (!(link instanceof HTMLAnchorElement) || (link.target && link.target !== '_self') || link.hasAttribute('download')) return;
      const url = new URL(link.href);
      if (!url.hash || url.origin !== location.origin || url.pathname !== location.pathname || url.search !== location.search) return;
      if (scrollToHash(url.hash)) event.preventDefault();
    };
    document.addEventListener('click', onClick, true);
    return () => document.removeEventListener('click', onClick, true);
  }, []);
  return null;
}
