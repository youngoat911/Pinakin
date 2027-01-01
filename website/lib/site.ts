// Facts about the site that both server and client code use. Nothing here
// reads files, so client components can import it.

export const SITE_NAME = 'Pinakin';
/**
 * Where GitHub Pages serves the site, without a slash at the end. The path
 * is the repository's name, capital P included: Pages paths are
 * case-sensitive, and /pinakin/ doesn't exist.
 */
export const SITE_URL = 'https://youngoat911.github.io/Pinakin';
export const REPO_URL = 'https://github.com/youngoat911/pinakin';
export const TAGLINE = 'Screenshots and screen recording for Linux on Wayland, that AI agents can use over MCP';

/** The base path the site is served under: "/pinakin" on GitHub Pages, "" locally. */
export const BASE_PATH = process.env.NEXT_PUBLIC_BASE_PATH ?? '';

/**
 * Puts the base path in front of a path in the site, for plain <img>, <a>
 * and fetch(). next/link and the router add it themselves: don't use this
 * for their href.
 */
export function withBase(path: string): string {
  return path.startsWith('/') ? `${BASE_PATH}${path}` : path;
}

/** A docs page and the files in docs/ it is made from, in order. */
export type DocPage = {
  slug: string;
  /** The path without the base path, with the slash at the end. */
  href: string;
  /** The page's <h1>. */
  title: string;
  /** The page's name in the sidebar, the search results and prev/next. */
  short: string;
  /** One sentence, for the page's meta description and the home page's cards. */
  description: string;
  /**
   * The files in docs/ the page shows. The first gives the page its sections
   * as they are; each one after it becomes one more section of the page, under
   * `heading`, with its own headings one level down.
   */
  sources: { file: string; heading?: string }[];
};

export const DOC_PAGES: DocPage[] = [
  {
    slug: 'install',
    href: '/docs/install/',
    title: 'Installing Pinakin',
    short: 'Install',
    description: 'The package for each distro, video encoders, building from source, the daemon and starting the app at login.',
    sources: [{ file: 'install.md' }],
  },
  {
    slug: 'usage',
    href: '/docs/usage/',
    title: 'Using Pinakin',
    short: 'Use Pinakin',
    description: 'The commands, the desktop app, the config file, and keyboard shortcuts and the portal for each compositor.',
    sources: [{ file: 'usage.md' }, { file: 'compositors.md', heading: 'Compositor setup' }],
  },
  {
    slug: 'agents',
    href: '/docs/agents/',
    title: 'Connecting AI agents',
    short: 'AI agents',
    description: 'Connecting Claude Code, Codex and other MCP clients, the tools they get, and the privacy controls.',
    sources: [{ file: 'mcp.md' }, { file: 'privacy.md', heading: 'Privacy' }],
  },
];

/** Files in docs/ the site doesn't show: links to them go to GitHub. */
export const GITHUB_ONLY_DOCS = ['CONTRIBUTING.md', 'releasing.md', 'decisions.md', 'release-checklist.md', 'apt-repository.md'];

/** Links to things that live on GitHub, for the sidebar and the footer. */
export const GITHUB_LINKS = {
  source: REPO_URL,
  releases: `${REPO_URL}/releases`,
  latestRelease: `${REPO_URL}/releases/latest`,
  issues: `${REPO_URL}/issues`,
  newIssue: `${REPO_URL}/issues/new/choose`,
  contributing: `${REPO_URL}/blob/main/docs/CONTRIBUTING.md`,
  decisions: `${REPO_URL}/blob/main/docs/decisions.md`,
  security: `${REPO_URL}/blob/main/SECURITY.md`,
  codeOfConduct: `${REPO_URL}/blob/main/CODE_OF_CONDUCT.md`,
  knownLimits: `${REPO_URL}#known-limits`,
};

/** The URL of a file in the repo on GitHub, e.g. editUrl('docs/usage.md'). */
export function blobUrl(repoPath: string): string {
  return `${REPO_URL}/blob/main/${repoPath}`;
}
export function editUrl(repoPath: string): string {
  return `${REPO_URL}/edit/main/${repoPath}`;
}
