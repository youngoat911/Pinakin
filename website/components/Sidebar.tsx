'use client';

// The dark column on the left: the brand block with search, the pages, the
// project's links on GitHub, and the theme toggle. From 1024px it is always
// there; below, it is the drawer that ShellFrame opens from the top bar.
import Link from 'next/link';
import { usePathname } from 'next/navigation';
import { useSyncExternalStore } from 'react';
import type { JSX, MouseEvent, RefObject, SVGProps } from 'react';
import { DOC_PAGES, GITHUB_LINKS, REPO_URL, withBase } from '@/lib/site';
import type { Heading } from '@/lib/types';
import { openSearch } from './events';
import {
  IconBook,
  IconBot,
  IconClose,
  IconDownload,
  IconExternal,
  IconGithub,
  IconSearch,
  IconTerminal,
} from './icons';
import ThemeToggle from './ThemeToggle';

type Icon = (props: SVGProps<SVGSVGElement>) => JSX.Element;

const PAGE_ICONS: Record<string, Icon> = { install: IconDownload, usage: IconTerminal, agents: IconBot };

const PAGES: { href: string; label: string; slug: string | null; Icon: Icon }[] = [
  { href: '/', label: 'Home', slug: null, Icon: IconBook },
  ...DOC_PAGES.map((page) => ({
    href: page.href,
    label: page.short,
    slug: page.slug,
    Icon: PAGE_ICONS[page.slug] ?? IconBook,
  })),
];

const PROJECT_LINKS = [
  { href: GITHUB_LINKS.source, label: 'Source code' },
  { href: GITHUB_LINKS.releases, label: 'Releases' },
  { href: GITHUB_LINKS.contributing, label: 'Contributing' },
  { href: GITHUB_LINKS.newIssue, label: 'Report a bug' },
];

/** Paths compare with a slash at the end, as the site's links have. */
function withSlash(path: string): string {
  return path.endsWith('/') ? path : `${path}/`;
}

/** Whether to show ⌘K rather than Ctrl+K. Only the browser knows, so the
 *  server's HTML always says Ctrl and the page corrects it as it starts. */
const noSubscribe = () => () => {};
const isApple = () => /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);
const notApple = () => false;

type Props = {
  version: string;
  /** Each docs page's headings, by slug: the current page lists its sections. */
  outlines: Record<string, Heading[]>;
  /** Whether the drawer is open, below 1024px. */
  open: boolean;
  onClose: () => void;
  closeButtonRef: RefObject<HTMLButtonElement | null>;
};

export default function Sidebar({ version, outlines, open, onClose, closeButtonRef }: Props) {
  const pathname = withSlash(usePathname());
  const apple = useSyncExternalStore(noSubscribe, isApple, notApple);

  // Following any link closes the drawer, even one to a section of the
  // page already open, which changes neither the path nor (with Next's
  // router) fires hashchange.
  const closeOnLink = (event: MouseEvent<HTMLDivElement>) => {
    if (event.target instanceof Element && event.target.closest('a')) onClose();
  };

  return (
    <div id="sidebar" className="sidebar" data-open={open ? 'true' : undefined} onClick={closeOnLink}>
      <div className="sidebar-brand">
        <div className="brand">
          <img className="brand-icon" src={withBase('/icon.svg')} alt="" width={36} height={36} />
          <Link href="/" className="brand-name">
            Pinakin
          </Link>
          <a className="brand-version" href={`${REPO_URL}/releases/tag/v${version}`}>
            Version {version}
          </a>
          <button
            ref={closeButtonRef}
            type="button"
            className="icon-btn sidebar-close"
            aria-label="Close menu"
            onClick={onClose}
          >
            <IconClose />
          </button>
        </div>
        <button
          type="button"
          className="search-field"
          onClick={openSearch}
          aria-keyshortcuts={apple ? 'Meta+K' : 'Control+K'}
        >
          <IconSearch className="search-field-icon" />
          <span className="search-field-text">Search the docs</span>
          <span className="search-field-keys" aria-hidden="true">
            <kbd>{apple ? '⌘' : 'Ctrl'}</kbd>
            <kbd>K</kbd>
          </span>
        </button>
      </div>

      <nav className="sidebar-nav" aria-label="Documentation">
        <ul className="nav-list">
          {PAGES.map(({ href, label, slug, Icon }) => {
            const current = pathname === href;
            const sections = current && slug ? (outlines[slug] ?? []).filter((h) => h.depth === 2) : [];
            return (
              <li key={href}>
                <Link href={href} className="nav-link" aria-current={current ? 'page' : undefined}>
                  <Icon className="nav-icon" />
                  {label}
                </Link>
                {sections.length > 0 && (
                  <ul className="nav-sections">
                    {sections.map((heading) => (
                      <li key={heading.id}>
                        <Link href={`${href}#${heading.id}`} className="nav-section">
                          {heading.text}
                        </Link>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            );
          })}
        </ul>

        <p className="nav-group" id="nav-project">
          Project
        </p>
        <ul className="nav-list" aria-labelledby="nav-project">
          {PROJECT_LINKS.map((link) => (
            <li key={link.href}>
              <a className="nav-link nav-link--out" href={link.href}>
                {link.label}
                <IconExternal className="nav-out" />
              </a>
            </li>
          ))}
        </ul>
      </nav>

      <div className="sidebar-foot">
        <ThemeToggle />
        <a className="icon-btn" href={GITHUB_LINKS.source} aria-label="Pinakin on GitHub" title="Pinakin on GitHub">
          <IconGithub />
        </a>
      </div>
    </div>
  );
}
