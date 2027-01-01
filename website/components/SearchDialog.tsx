'use client';

// Search over every section of the site, in a dialog. It opens on Ctrl+K
// (⌘K on a Mac), on / when the reader isn't typing in a field, and on
// openSearch(). The index, /search.json, is fetched the first time it opens.
import { useRouter } from 'next/navigation';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ChangeEvent, KeyboardEvent as ReactKeyboardEvent, MouseEvent, ReactNode } from 'react';
import { GITHUB_LINKS, withBase } from '@/lib/site';
import type { SearchEntry } from '@/lib/types';
import { SEARCH_EVENT, openSearch, scrollToHash } from './events';
import { IconArrowRight, IconClose, IconSearch } from './icons';

const MAX_RESULTS = 12;
const LIST_ID = 'search-results';
const optionId = (index: number) => `search-option-${index}`;

/** What the dialog offers before anything is typed. */
const SUGGESTIONS = [
  { title: 'Install on Fedora', page: 'Install', href: '/docs/install/#from-a-package' },
  { title: 'Keyboard shortcuts on niri', page: 'Use Pinakin', href: '/docs/usage/#niri' },
  { title: 'Connect Claude Code', page: 'AI agents', href: '/docs/agents/#claude-code' },
  { title: 'Private mode', page: 'AI agents', href: '/docs/agents/#private-mode' },
  { title: 'Download', page: 'Home', href: '/#download' },
];

/** One row in the list: its place in the list, where it goes, and what it shows. */
type Option = { index: number; href: string; title: string; detail: string };
type Group = { label: string; options: Option[] };

// ---------- The index ----------

let indexRequest: Promise<SearchEntry[]> | null = null;

/** Fetches the index once for the page's life; after a failure, the next call tries again. */
function loadIndex(): Promise<SearchEntry[]> {
  indexRequest ??= fetch(withBase('/search.json'))
    .then((response) => {
      if (!response.ok) throw new Error(`search.json: HTTP ${response.status}`);
      return response.json() as Promise<unknown>;
    })
    .then((data) => {
      if (!Array.isArray(data)) throw new Error('search.json is not a list');
      return data as SearchEntry[];
    })
    .catch((error: unknown) => {
      indexRequest = null;
      throw error;
    });
  return indexRequest;
}

// ---------- Matching ----------

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** The query's words, lowercased, each once. */
function termsOf(query: string): string[] {
  return [...new Set(query.toLowerCase().split(/\s+/).filter(Boolean))];
}

/** Finds any of the terms, longest first so "config" beats "con". */
function matcherFor(terms: string[]): RegExp | null {
  if (terms.length === 0) return null;
  const sorted = [...terms].sort((a, b) => b.length - a.length);
  return new RegExp(sorted.map(escapeRegExp).join('|'), 'gi');
}

/**
 * The entries that hold every term, best first. A term in the title counts
 * far more than one in the text (more again at the start of a word), and a
 * title that starts with the whole query comes first of all. On a tie the
 * entry earlier in the index, so on an earlier page, wins.
 */
function rank(entries: SearchEntry[], terms: string[]): SearchEntry[] {
  const phrase = terms.join(' ');
  const wordStarts = terms.map((term) => new RegExp(`(^|[^\\p{L}\\p{N}])${escapeRegExp(term)}`, 'u'));
  const scored: { entry: SearchEntry; score: number; order: number }[] = [];

  entries.forEach((entry, order) => {
    const title = entry.title.toLowerCase();
    const text = entry.text.toLowerCase();
    const page = entry.page.toLowerCase();
    let score = 0;
    for (const [i, term] of terms.entries()) {
      if (title.includes(term)) score += wordStarts[i].test(title) ? 14 : 10;
      else if (text.includes(term)) score += 1;
      else if (!page.includes(term)) return; // a term found nowhere: not a match
    }
    if (title === phrase) score += 60;
    else if (title.startsWith(phrase)) score += 40;
    scored.push({ entry, score, order });
  });

  return scored
    .sort((a, b) => b.score - a.score || a.order - b.order)
    .slice(0, MAX_RESULTS)
    .map(({ entry }) => entry);
}

/** A line of the text around its first match, so the match is in view. */
function snippetOf(text: string, matcher: RegExp): string {
  const at = Math.max(text.search(matcher), 0);
  let start = Math.max(0, at - 30);
  if (start > 0) {
    // Start on a whole word.
    const space = text.indexOf(' ', start);
    if (space !== -1 && space < at) start = space + 1;
  }
  const end = Math.min(text.length, start + 160);
  return `${start > 0 ? '…' : ''}${text.slice(start, end)}${end < text.length ? '…' : ''}`;
}

/** The text with each match in a <mark>. */
function highlight(text: string, matcher: RegExp | null): ReactNode {
  if (!matcher) return text;
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(matcher)) {
    const at = match.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    parts.push(<mark key={at}>{match[0]}</mark>);
    last = at + match[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}

/** The results under their pages' names, pages in the order of their best result. */
function groupByPage(entries: SearchEntry[], matcher: RegExp): Group[] {
  const groups: Group[] = [];
  for (const entry of entries) {
    let group = groups.find((g) => g.label === entry.page);
    if (!group) {
      group = { label: entry.page, options: [] };
      groups.push(group);
    }
    group.options.push({ index: 0, href: entry.href, title: entry.title, detail: snippetOf(entry.text, matcher) });
  }
  // Number the rows in the order they show, for the arrow keys.
  let index = 0;
  for (const group of groups) for (const option of group.options) option.index = index++;
  return groups;
}

const SUGGESTION_GROUPS: Group[] = [
  {
    label: 'Suggestions',
    options: SUGGESTIONS.map((s, index) => ({ index, href: s.href, title: s.title, detail: s.page })),
  },
];

/** Whether a key press is someone typing, which / mustn't interrupt. */
function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT')
  );
}

// ---------- The dialog ----------

export default function SearchDialog() {
  const router = useRouter();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const openerRef = useRef<HTMLElement | null>(null);

  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const [entries, setEntries] = useState<SearchEntry[] | null>(null);
  const [failed, setFailed] = useState(false);

  const show = useCallback(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (!dialog.open) {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      dialog.showModal();
      setOpen(true);
      setFailed(false);
      setActive(0);
    }
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  const hide = useCallback(() => dialogRef.current?.close(), []);

  // The dialog's close event: after Esc, a pick, the close button or a click outside.
  const onClose = () => {
    setOpen(false);
    const opener = openerRef.current;
    openerRef.current = null;
    // The opener may be hidden by now: the search button in the drawer,
    // which closes when search opens.
    const visible = opener?.checkVisibility?.({ visibilityProperty: true, checkVisibilityCSS: true }) !== false;
    if (opener?.isConnected && visible) opener.focus({ preventScroll: true });
  };

  // The ways to open it from anywhere on the page. The keys open it through
  // openSearch() too, so everything that listens for search hears them.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      const plain = !event.ctrlKey && !event.metaKey && !event.altKey;
      const commandK = (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'k';
      if (commandK || (plain && event.key === '/' && !isTyping(event.target))) {
        event.preventDefault();
        openSearch();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener(SEARCH_EVENT, show);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener(SEARCH_EVENT, show);
    };
  }, [show]);

  // Fetch the index the first time the dialog opens (and again after a failure).
  useEffect(() => {
    if (!open || entries || failed) return;
    let current = true;
    loadIndex().then(
      (data) => current && setEntries(data),
      () => current && setFailed(true),
    );
    return () => {
      current = false;
    };
  }, [open, entries, failed]);

  const terms = useMemo(() => termsOf(query), [query]);
  const matcher = useMemo(() => matcherFor(terms), [terms]);
  const groups = useMemo(() => {
    if (!matcher) return SUGGESTION_GROUPS;
    return entries ? groupByPage(rank(entries, terms), matcher) : [];
  }, [entries, terms, matcher]);
  const options = useMemo(() => groups.flatMap((group) => group.options), [groups]);

  // Keep the row the arrow keys reached in view.
  useEffect(() => {
    if (!open) return;
    listRef.current?.querySelector(`#${optionId(active)}`)?.scrollIntoView({ block: 'nearest' });
  }, [active, open, options]);

  const go = (href: string) => {
    hide();
    // A section of this page: the router wouldn't scroll if the address already ends in its #id.
    const url = new URL(withBase(href), location.href);
    if (url.hash && url.pathname === location.pathname && scrollToHash(url.hash)) return;
    router.push(href);
  };

  const onChange = (event: ChangeEvent<HTMLInputElement>) => {
    setQuery(event.target.value);
    setActive(0);
  };

  const onInputKey = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (options.length === 0) return;
      const step = event.key === 'ArrowDown' ? 1 : -1;
      setActive((index) => (index + step + options.length) % options.length);
    } else if (event.key === 'Enter') {
      const option = options[active];
      if (option) {
        event.preventDefault();
        go(option.href);
      }
    }
  };

  // A click on the backdrop lands on the <dialog> itself: the panel fills the rest.
  const onDialogClick = (event: MouseEvent<HTMLDialogElement>) => {
    if (event.target === event.currentTarget) hide();
  };

  const searching = matcher !== null;
  const state = !searching ? 'idle' : entries ? 'ready' : failed ? 'error' : 'loading';
  const shown = query.trim();
  const issuesUrl = `${GITHUB_LINKS.issues}?q=${encodeURIComponent(`is:issue ${shown}`)}`;
  const announcement =
    state === 'ready' ? (options.length > 0 ? `${options.length} result${options.length === 1 ? '' : 's'}` : 'No results') : '';

  return (
    <dialog ref={dialogRef} className="search-dialog" aria-label="Search the docs" onClose={onClose} onClick={onDialogClick}>
      <div className="search-panel">
        <div className="search-head">
          <IconSearch className="search-head-icon" />
          <input
            ref={inputRef}
            className="search-input"
            type="text"
            role="combobox"
            aria-label="Search the docs"
            aria-expanded={options.length > 0}
            aria-controls={LIST_ID}
            aria-activedescendant={options.length > 0 ? optionId(active) : undefined}
            aria-autocomplete="list"
            placeholder="Search the docs"
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="off"
            spellCheck={false}
            enterKeyHint="go"
            value={query}
            onChange={onChange}
            onKeyDown={onInputKey}
          />
          <button type="button" className="icon-btn search-close" aria-label="Close search" onClick={hide}>
            <IconClose />
          </button>
        </div>

        <div className="search-body">
          <div ref={listRef} id={LIST_ID} role="listbox" aria-label="Results" className="search-list">
            {groups.map((group) => (
              <div key={group.label} role="group" aria-labelledby={`${LIST_ID}-${group.options[0].index}-group`}>
                <div className="search-group" id={`${LIST_ID}-${group.options[0].index}-group`} role="presentation">
                  {group.label}
                </div>
                {group.options.map((option) => (
                  <div
                    key={option.index}
                    id={optionId(option.index)}
                    role="option"
                    aria-selected={option.index === active}
                    className="search-option"
                    // Keep the focus in the field; the click itself picks.
                    onMouseDown={(event) => event.preventDefault()}
                    onMouseMove={() => setActive(option.index)}
                    onClick={() => go(option.href)}
                  >
                    <span className="search-option-text">
                      <span className="search-option-title">{highlight(option.title, matcher)}</span>
                      {option.detail && <span className="search-option-detail">{highlight(option.detail, matcher)}</span>}
                    </span>
                    <IconArrowRight className="search-option-go" />
                  </div>
                ))}
              </div>
            ))}
          </div>

          {state === 'loading' && <p className="search-message">Loading the search index…</p>}
          {state === 'error' && (
            <p className="search-message">
              The search index didn’t load.{' '}
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setFailed(false)}>
                Try again
              </button>
            </p>
          )}
          {state === 'ready' && options.length === 0 && (
            <p className="search-message">
              Nothing found for “{shown}”. <a href={issuesUrl}>Search the issues on GitHub</a>
            </p>
          )}
        </div>

        <div className="search-foot" aria-hidden="true">
          <span>
            <kbd>↑</kbd>
            <kbd>↓</kbd> to move
          </span>
          <span>
            <kbd>Enter</kbd> to open
          </span>
          <span>
            <kbd>Esc</kbd> to close
          </span>
        </div>
        <p className="visually-hidden" role="status">
          {announcement}
        </p>
      </div>
    </dialog>
  );
}
