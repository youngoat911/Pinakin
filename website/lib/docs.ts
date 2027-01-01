// The docs pages: the Markdown files in docs/ made into HTML, with their
// outlines and the search index, at build time. Server code only: it reads
// files. A link in the docs that goes nowhere stops the build.
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { Marked, type MarkedToken, type Token, type Tokens } from 'marked';
import { DOC_PAGES, GITHUB_ONLY_DOCS, blobUrl, withBase, type DocPage } from '@/lib/site';
import type { Heading, SearchEntry } from '@/lib/types';

export type RenderedPage = { page: DocPage; html: string; headings: Heading[] };

/** The build runs in website/, so the repository is one folder up. */
const REPO = path.join(process.cwd(), '..');

/** Ids the layout, Sidebar, Toc and SearchDialog use on every docs page, which no heading may take. */
const RESERVED_IDS = ['content', 'sidebar', 'nav-project', 'toc-label', 'search-results'];

/** The label shown above a code block, by its language; others get none. */
const CODE_LABELS: { [lang: string]: string | undefined } = {
  sh: 'Shell',
  bash: 'Shell',
  shell: 'Shell',
  toml: 'TOML',
  kdl: 'KDL',
  lua: 'Lua',
  json: 'JSON',
  conf: 'Config',
};

// The copy button every code block has; the icon is IconCopy from components/icons.tsx.
// CopyHandler (in the layout) makes it work.
const COPY_BUTTON =
  '<button type="button" class="copy-btn" data-copy aria-label="Copy to clipboard">' +
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="1em" height="1em" fill="none" ' +
  'stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">' +
  '<rect x="9" y="9" width="11" height="11" rx="2"/>' +
  '<path d="M5 15h-.5A1.5 1.5 0 0 1 3 13.5v-9A1.5 1.5 0 0 1 4.5 3h9A1.5 1.5 0 0 1 15 4.5V5"/>' +
  '</svg><span class="copy-label">Copy</span></button>';

/** The home page's sections, which aren't made from Markdown. */
const HOME_ENTRIES: SearchEntry[] = [
  {
    page: 'Home',
    title: 'Download Pinakin',
    href: '/#download',
    text: 'Install commands for Fedora 45, Fedora 44, openSUSE Tumbleweed, openSUSE Leap 16.0, Arch Linux, CachyOS, EndeavourOS, Debian 13, Ubuntu 24.04, Pop!_OS 24.04 and Ubuntu 26.04. rpm deb pacman package download',
  },
  {
    page: 'Home',
    title: 'Share Pinakin',
    href: '/#share',
    text: 'Share a link to Pinakin on X, Bluesky, Reddit, Hacker News, WhatsApp, Telegram or by email.',
  },
];

const ENTITIES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (char) => ENTITIES[char]);
}

/** The id of each heading token, set before the tokens are rendered. */
const headingIds = new WeakMap<Tokens.Heading, string>();

const marked = new Marked({ gfm: true });
marked.use({
  renderer: {
    // No doc uses raw HTML on purpose, so it shows as text: "Allow <agent> to see your screen?"
    html({ text }) {
      return escapeHtml(text);
    },

    // The whole heading links to itself, so the reader can click it or copy its link.
    // The "#" is only a hint for the eye: screen readers hear the heading's text.
    heading(token) {
      const id = headingIds.get(token);
      if (id === undefined) throw new Error(`docs: the heading "${token.text}" is inside a list or a quote; headings must be at the top level`);
      const tag = `h${token.depth}`;
      return (
        `<${tag} id="${id}"><a class="heading-anchor" href="#${id}">${this.parser.parseInline(token.tokens)}` +
        `<span class="heading-hash" aria-hidden="true">#</span></a></${tag}>\n`
      );
    },

    code({ text, lang }) {
      const name = (lang ?? '').trim().split(/\s+/)[0].toLowerCase();
      const label = CODE_LABELS[name];
      const head = (label ? `<span class="code-lang">${label}</span>` : '') + COPY_BUTTON;
      const langClass = name ? ` class="language-${escapeHtml(name)}"` : '';
      // No newline at the end, so a copied command doesn't run as soon as it's pasted.
      const code = escapeHtml(text.replace(/\n+$/, ''));
      return `<div class="code-block"><div class="code-head">${head}</div><pre><code${langClass}>${code}</code></pre></div>\n`;
    },

    // hrefs are already resolved by resolveLink().
    link({ href, title, text, tokens, autolink }) {
      const inner = autolink ? escapeHtml(text) : this.parser.parseInline(tokens);
      const titleAttr = title ? ` title="${escapeHtml(title)}"` : '';
      const rel = /^https?:/i.test(href) ? ' rel="noopener"' : '';
      return `<a href="${escapeHtml(href)}"${titleAttr}${rel}>${inner}</a>`;
    },

    // In a box of its own, so a wide table scrolls by itself on a phone instead of the page.
    table(token) {
      const row = (cells: Tokens.TableCell[]) => this.tablerow({ text: cells.map((cell) => this.tablecell(cell)).join('') });
      const body = token.rows.map(row).join('');
      return (
        `<div class="table-wrap" tabindex="0" role="region" aria-label="Table"><table>` +
        `<thead>${row(token.header)}</thead>${body && `<tbody>${body}</tbody>`}</table></div>\n`
      );
    },
  },
});

// Renders inline tokens as plain text, for heading ids, the outline and the search index.
const textParser = new marked.Parser(marked.defaults);

function collapse(text: string): string {
  return text.replace(/\s+/g, ' ').trim();
}

function inlineText(tokens: Token[]): string {
  return collapse(textParser.parseInline(tokens, textParser.textRenderer));
}

/** A block token as plain text, for the search index. */
function blockText(token: Token): string {
  const t = token as MarkedToken;
  switch (t.type) {
    case 'paragraph':
    case 'heading':
      return inlineText(t.tokens);
    case 'text':
      return t.tokens ? inlineText(t.tokens) : t.text;
    case 'code':
    case 'html':
      return t.text;
    case 'blockquote':
      return t.tokens.map(blockText).join(' ');
    case 'list':
      return t.items.map((item) => item.tokens.map(blockText).join(' ')).join(' ');
    case 'table':
      return [t.header, ...t.rows]
        .flat()
        .map((cell) => inlineText(cell.tokens))
        .join(' ');
    default:
      return '';
  }
}

/** Cuts text to about `max` characters, at a space. */
function clip(text: string, max = 600): string {
  if (text.length <= max) return text;
  const end = text.lastIndexOf(' ', max);
  return `${text.slice(0, end > 0 ? end : max)}…`;
}

/** The id GitHub gives a heading: lower case, without punctuation, spaces as hyphens. */
function githubSlug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N} _-]/gu, '')
    .replace(/ /g, '-');
}

/** `base`, or `base-1`, `base-2`... if that is taken; then marks it taken. */
function takeId(taken: Set<string>, base: string): string {
  let id = base;
  for (let n = 1; taken.has(id); n++) id = `${base}-${n}`;
  taken.add(id);
  return id;
}

/** One file in docs/, as it appears on its page. */
type Source = {
  file: string;
  page: DocPage;
  tokens: Token[];
  /** Where a link to the file without a #fragment goes: its section's id, or '' for the top of the page. */
  sectionId: string;
  /** What the site calls the file: its page's title, or its section's heading. */
  title: string;
  /** The file's own heading ids, as GitHub makes them, to their ids on the page. */
  ids: Map<string, string>;
};

/** A heading and the blocks up to the next one. The first section of a page has no heading. */
type Section = { heading?: { token: Tokens.Heading; id: string; text: string }; blocks: Token[] };

/** The heading for a file that a page shows below another one. */
function sectionHeading(text: string, id: string): Tokens.Heading {
  const token = marked.lexer(`## ${text}`)[0] as MarkedToken;
  if (token.type !== 'heading') throw new Error(`lib/site.ts: "${text}" can't be a heading`);
  headingIds.set(token, id);
  return token;
}

/** Reads a page's files, splits them into sections at their headings, and gives each heading its id. */
function layOut(page: DocPage, sources: Map<string, Source>): Section[] {
  const taken = new Set(RESERVED_IDS);
  let section: Section = { blocks: [] };
  const sections = [section];

  page.sources.forEach(({ file, heading }, index) => {
    const tokens = marked.lexer(readFileSync(path.join(REPO, 'docs', file), 'utf8'));
    const ownIds = new Set<string>();
    const ids = new Map<string, string>();
    let sectionId = '';
    // Each file after the first becomes one more h2 section, its own headings one level down.
    const shift = index === 0 ? 0 : 1;
    if (index > 0) {
      if (!heading) throw new Error(`lib/site.ts: ${file} on the "${page.slug}" page needs a heading`);
      sectionId = takeId(taken, githubSlug(heading));
      section = { heading: { token: sectionHeading(heading, sectionId), id: sectionId, text: heading }, blocks: [] };
      sections.push(section);
    }

    for (const token of tokens) {
      const t = token as MarkedToken;
      if (t.type !== 'heading') {
        section.blocks.push(token);
        continue;
      }
      const text = inlineText(t.tokens);
      // Counted like GitHub does, within this file, so links written for GitHub work here.
      const own = takeId(ownIds, githubSlug(text));
      // The file's title: the page's <h1> or the section's heading stands in for it.
      if (t.depth === 1) {
        ids.set(own, sectionId);
        continue;
      }
      t.depth = Math.min(t.depth + shift, 6);
      const id = takeId(taken, own || 'section');
      ids.set(own, id);
      headingIds.set(t, id);
      section = { heading: { token: t, id, text }, blocks: [] };
      sections.push(section);
    }
    sources.set(file, { file, page, tokens, sectionId, title: heading ?? page.title, ids });
  });
  return sections;
}

/**
 * Where a link in a doc goes on the site: a page of the site for the files
 * it shows, GitHub for the other files in the repository. Throws when the
 * file or the heading doesn't exist.
 */
function resolveLink(href: string, from: Source, sources: Map<string, Source>): string {
  // A link with a scheme (https:, mailto:) stays as it is.
  if (/^[a-z][a-z\d+.-]*:/i.test(href)) return href;
  const broken = (why: string) => new Error(`Broken link in docs/${from.file}: "${href}" ${why}`);
  const hashAt = href.indexOf('#');
  const target = hashAt < 0 ? href : href.slice(0, hashAt);
  const hash = hashAt < 0 ? '' : href.slice(hashAt);
  const fragment = decodeURIComponent(hash.slice(1));

  const toPage = (to: Source) => {
    const id = fragment ? to.ids.get(fragment) : to.sectionId;
    if (id === undefined) throw broken(`goes to a heading that docs/${to.file} doesn't have`);
    return withBase(to.page.href) + (id ? `#${id}` : '');
  };
  if (target === '') return toPage(from);
  if (target.startsWith('/')) throw broken('is an absolute path; links must be relative to docs/');

  const repoPath = path.posix.join('docs', target); // "../README.md" is "README.md"
  if (repoPath.startsWith('../')) throw broken('goes outside the repository');
  const doc = path.posix.dirname(repoPath) === 'docs' ? path.posix.basename(repoPath) : '';
  const shown = sources.get(doc);
  if (shown) return toPage(shown);
  if (doc.endsWith('.md') && !GITHUB_ONLY_DOCS.includes(doc)) {
    throw broken(`goes to docs/${doc}, which no page shows and GITHUB_ONLY_DOCS in lib/site.ts doesn't list`);
  }
  if (!existsSync(path.join(REPO, repoPath))) throw broken(`goes to ${repoPath}, which doesn't exist`);
  return blobUrl(repoPath) + hash;
}

type Site = { pages: Map<string, RenderedPage>; search: SearchEntry[] };

function buildSite(): Site {
  // First every page's ids, since a link can go to a heading on another page.
  const sources = new Map<string, Source>();
  const layouts = DOC_PAGES.map((page) => ({ page, sections: layOut(page, sources) }));
  for (const source of sources.values()) {
    marked.walkTokens(source.tokens, (token) => {
      const t = token as MarkedToken;
      if (t.type !== 'link') return;
      // On GitHub a link reads "compositors.md"; here it reads "Compositor setup".
      const named = sources.get(t.text);
      if (named && t.href.split('#')[0] === t.text) {
        t.tokens = [{ type: 'text', raw: named.title, text: named.title, escaped: false }];
      }
      t.href = resolveLink(t.href, source, sources);
    });
  }

  const pages = new Map<string, RenderedPage>();
  const search = [...HOME_ENTRIES];
  for (const { page, sections } of layouts) {
    let html = '';
    const headings: Heading[] = [];
    for (const { heading, blocks } of sections) {
      if (heading) html += marked.parser([heading.token]);
      html += marked.parser(blocks);
      const text = blocks.map(blockText).join(' ');
      if (!heading) {
        search.push({ page: page.short, title: page.title, href: page.href, text: clip(collapse(`${page.description} ${text}`)) });
        continue;
      }
      search.push({ page: page.short, title: heading.text, href: `${page.href}#${heading.id}`, text: clip(collapse(text)) });
      const depth = heading.token.depth;
      if (depth === 2 || depth === 3) headings.push({ depth, id: heading.id, text: heading.text });
    }
    pages.set(page.slug, { page, html, headings });
  }
  return { pages, search };
}

let built: Site | undefined;

/** Does the work once per build; in `next dev`, on every call, so edits to docs/ show on reload. */
function site(): Site {
  if (!built || process.env.NODE_ENV === 'development') built = buildSite();
  return built;
}

export function getDocPage(slug: string): RenderedPage {
  const page = site().pages.get(slug);
  if (!page) throw new Error(`No docs page "${slug}"`);
  return page;
}

/** Each page's outline: its h2 and h3 headings, by slug. */
export function getAllOutlines(): Record<string, Heading[]> {
  return Object.fromEntries([...site().pages].map(([slug, { headings }]): [string, Heading[]] => [slug, headings]));
}

/**
 * One entry for each section of the site: the top of each docs page, each
 * of its headings (h4 too, which the outline leaves out) and the home
 * page's sections. hrefs are without the base path.
 */
export function getSearchIndex(): SearchEntry[] {
  return site().search;
}
