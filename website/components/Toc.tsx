'use client';

// "On this page": the sections of a docs page. As 'aside' it is the sticky
// list in the right-hand column, which follows the section in view; as
// 'inline' it is a folded list at the top of the page on narrower screens.
// Links are plain #anchors: html's scroll-padding-top keeps the heading
// clear of the top bar.
import { useEffect, useRef, useState } from 'react';
import type { MouseEvent } from 'react';
import type { Heading } from '@/lib/types';
import { IconChevronDown } from './icons';

type Props = { headings: Heading[]; variant: 'aside' | 'inline' };

function TocList({ headings, active }: { headings: Heading[]; active?: string | null }) {
  return (
    <ul className="toc-list">
      {headings.map((heading) => (
        <li key={heading.id} className={heading.depth === 3 ? 'toc-item toc-item--sub' : 'toc-item'}>
          <a
            href={`#${heading.id}`}
            className="toc-link"
            aria-current={heading.id === active ? 'location' : undefined}
          >
            {heading.text}
          </a>
        </li>
      ))}
    </ul>
  );
}

/** The id of the section being read: the last heading above the top third
 *  of the window, or the last heading once the page is scrolled to its end. */
function useActiveHeading(headings: Heading[], enabled: boolean): string | null {
  const [active, setActive] = useState<string | null>(null);

  useEffect(() => {
    if (!enabled) return;
    const elements = headings
      .map((heading) => document.getElementById(heading.id))
      .filter((el): el is HTMLElement => el !== null);
    if (elements.length === 0) return;

    const topbar = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--topbar-h')) || 56;
    let atEnd = false;

    const update = () => {
      if (atEnd) {
        setActive(elements[elements.length - 1].id);
        return;
      }
      // The bottom of the band the observer below watches.
      const line = window.innerHeight * 0.3;
      let current: string | null = null;
      for (const el of elements) {
        if (el.getBoundingClientRect().top > line) break;
        current = el.id;
      }
      setActive(current);
    };

    // A heading crossing the band under the top bar is the moment the
    // answer can change; update() then works it out from positions.
    const crossing = new IntersectionObserver(update, { rootMargin: `-${topbar}px 0px -70% 0px` });
    for (const el of elements) crossing.observe(el);

    // Short last sections never reach the band: once the footer is (all
    // but) fully in view on a page that has been scrolled, the page is at
    // its end. Not quite 1, as a ratio of exactly 1 may never be reported.
    const footer = document.querySelector('.site-footer');
    const end = new IntersectionObserver(
      ([entry]) => {
        atEnd = entry.intersectionRatio >= 0.95 && window.scrollY > 0;
        update();
      },
      { threshold: [0, 0.95] },
    );
    if (footer) end.observe(footer);

    update();
    return () => {
      crossing.disconnect();
      end.disconnect();
    };
  }, [headings, enabled]);

  return active;
}

export default function Toc({ headings, variant }: Props) {
  const active = useActiveHeading(headings, variant === 'aside');
  const details = useRef<HTMLDetailsElement>(null);

  if (headings.length === 0) return null;

  if (variant === 'inline') {
    // Fold the list away once a section is picked, so the section shows.
    const closeOnPick = (event: MouseEvent<HTMLElement>) => {
      if (event.target instanceof Element && event.target.closest('a') && details.current) {
        details.current.open = false;
      }
    };
    return (
      <details className="toc-inline" ref={details}>
        <summary>
          On this page
          <IconChevronDown className="toc-inline-chevron" />
        </summary>
        <nav aria-label="On this page" onClick={closeOnPick}>
          <TocList headings={headings} />
        </nav>
      </details>
    );
  }

  const backToTop = () => {
    // html's scroll-behavior makes this smooth, unless the reader asked for less motion.
    window.scrollTo({ top: 0 });
    document.getElementById('content')?.focus({ preventScroll: true });
  };

  return (
    <nav className="toc" aria-labelledby="toc-label">
      <p className="toc-label" id="toc-label">
        On this page
      </p>
      <TocList headings={headings} active={active} />
      <button type="button" className="toc-top" onClick={backToTop}>
        Back to top
      </button>
    </nav>
  );
}
