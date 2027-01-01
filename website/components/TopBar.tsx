'use client';

// The bar along the top of the page area. Below 1024px it carries what the
// sidebar would: the menu button, the name, search and the theme toggle.
// From 1024px the sidebar has those, and the bar only holds Download and
// GitHub.
import Link from 'next/link';
import type { RefObject } from 'react';
import { GITHUB_LINKS, withBase } from '@/lib/site';
import { openSearch } from './events';
import { IconDownload, IconGithub, IconMenu, IconSearch } from './icons';
import ThemeToggle from './ThemeToggle';

type Props = {
  menuOpen: boolean;
  onMenu: () => void;
  menuButtonRef: RefObject<HTMLButtonElement | null>;
};

export default function TopBar({ menuOpen, onMenu, menuButtonRef }: Props) {
  return (
    <header className="topbar">
      <div className="topbar-start narrow-only">
        <button
          ref={menuButtonRef}
          type="button"
          className="icon-btn"
          aria-label="Open menu"
          aria-expanded={menuOpen}
          aria-controls="sidebar"
          onClick={onMenu}
        >
          <IconMenu />
        </button>
        <Link href="/" className="topbar-brand">
          <img src={withBase('/icon.svg')} alt="" width={28} height={28} />
          <span>Pinakin</span>
        </Link>
      </div>

      <div className="topbar-end">
        <button type="button" className="icon-btn narrow-only" aria-label="Search the docs" onClick={openSearch}>
          <IconSearch />
        </button>
        <ThemeToggle className="narrow-only" />
        <Link href="/#download" className="btn btn-primary btn-sm wide-only">
          <IconDownload />
          Download
        </Link>
        <a
          className="icon-btn wide-only"
          href={GITHUB_LINKS.source}
          aria-label="Pinakin on GitHub"
          title="Pinakin on GitHub"
        >
          <IconGithub />
        </a>
      </div>
    </header>
  );
}
