// The home page: what Pinakin is, the tour, the download picker, the docs,
// what it does and sharing. The layout around it has the sidebar, the top
// bar, the footer and the rest of the metadata.
import type { Metadata } from 'next';
import Link from 'next/link';
import type { ComponentType, SVGProps } from 'react';
import DistroPicker from '@/components/DistroPicker';
import Share from '@/components/Share';
import Showcase from '@/components/Showcase';
import { IconArrowRight, IconBook, IconBot, IconCheck, IconDownload, IconGithub, IconTerminal } from '@/components/icons';
import { DOC_PAGES, GITHUB_LINKS, REPO_URL, SITE_URL, withBase } from '@/lib/site';
import { VERSION } from '@/lib/version';
import './home.css';

export const metadata: Metadata = {
  alternates: { canonical: `${SITE_URL}/` },
};

type Icon = ComponentType<SVGProps<SVGSVGElement>>;

type DocCard = { Icon: Icon; sections: { label: string; id: string }[] };

/** Each docs page's icon on its card, and the sections the card links to. */
const DOC_CARDS: Record<string, DocCard> = {
  install: {
    Icon: IconDownload,
    sections: [
      { label: 'From a package', id: 'from-a-package' },
      { label: 'From source', id: 'from-source' },
      { label: 'The daemon', id: 'the-daemon' },
    ],
  },
  usage: {
    Icon: IconTerminal,
    sections: [
      { label: 'Commands', id: 'commands' },
      { label: 'The desktop app', id: 'the-desktop-app' },
      { label: 'Compositor setup', id: 'compositor-setup' },
    ],
  },
  agents: {
    Icon: IconBot,
    sections: [
      { label: 'Claude Code', id: 'claude-code' },
      { label: 'Tools', id: 'tools' },
      { label: 'Privacy', id: 'privacy' },
    ],
  },
};

/** For a page added to DOC_PAGES later: a book, and no section links. */
const DEFAULT_CARD: DocCard = { Icon: IconBook, sections: [] };

const FEATURES = [
  {
    image: 'capture',
    title: 'Screenshots and recordings',
    href: '/docs/usage/#commands',
    text: 'Drag out an area with the capture bar, or take a whole display. Recordings are MP4.',
    alt: 'The capture bar over the screen, with Screenshot, Record, Area and Full screen.',
  },
  {
    image: 'draw',
    title: 'Draw on screenshots',
    href: '/docs/usage/#the-desktop-app',
    text: 'A preview after each capture, a pen and a highlighter, and the gallery.',
    alt: 'A screenshot open in Pinakin, with a highlighter stroke and a red circle drawn on it.',
  },
  {
    image: 'agent',
    title: 'Your agent sees the screen',
    href: '/docs/agents/',
    text: 'Claude Code, Codex or any MCP client takes screenshots and recordings.',
    alt: 'Claude Code asks Pinakin for a screenshot of display DP-1, then says the Save button is cut off.',
  },
  {
    image: 'consent',
    title: 'You stay in control',
    href: '/docs/agents/#privacy',
    text: 'Approval for each agent, private mode and an audit log.',
    alt: "Pinakin's prompt: Allow claude-code to see your screen? with Deny and Allow.",
  },
];

const FACTS = ['Linux · Wayland', 'MCP server for agents', 'Free: MIT or Apache-2.0', 'No accounts, no cloud'];

export default function HomePage() {
  return (
    <div className="page page--home">
      <div className="page-main">
        <section className="hero" aria-labelledby="hero-title">
          <a className="hero-pill" href={`${REPO_URL}/releases/tag/v${VERSION}`}>
            <strong>Version {VERSION}</strong> <span aria-hidden="true">·</span> what's new <IconArrowRight />
          </a>
          <h1 id="hero-title">
            <span className="hero-name">
              <img src={withBase('/icon.svg')} width={40} height={40} alt="" />
              Pinakin
              <span className="visually-hidden">: </span>
            </span>
            <span className="hero-headline">
              Screenshots and screen recording for <span className="hero-accent">Wayland</span>
            </span>
          </h1>
          <p className="hero-lead">
            A Linux app for you and for AI agents: Claude Code, Codex and other MCP clients use it to see the apps they
            build, so nobody has to paste screenshots.
          </p>
          <div className="hero-actions">
            <a className="btn btn-primary" href="#download">
              <IconDownload />
              Download
            </a>
            <Link className="btn btn-secondary" href="/docs/install/">
              Read the docs
            </Link>
            <a className="btn btn-ghost" href={REPO_URL}>
              <IconGithub />
              GitHub
            </a>
          </div>
          <p className="hero-note">
            Used day to day on niri, on Fedora 44. Read the <a href={GITHUB_LINKS.knownLimits}>known limits</a> first.
          </p>
          <ul className="hero-facts">
            {FACTS.map((fact) => (
              <li key={fact}>
                <IconCheck />
                {fact}
              </li>
            ))}
          </ul>
        </section>

        <div className="home-tour">
          <Showcase />
        </div>

        <section id="download" className="home-section" aria-labelledby="download-title">
          <h2 id="download-title">Download</h2>
          <p className="home-lead">Pick your distro, copy the command, and run it in a terminal.</p>
          <DistroPicker version={VERSION} />
        </section>

        <section id="docs" className="home-section home-docs" aria-labelledby="docs-title">
          <h2 id="docs-title">Read the docs</h2>
          <ul className="doc-cards">
            {DOC_PAGES.map((page) => {
              const { Icon, sections } = DOC_CARDS[page.slug] ?? DEFAULT_CARD;
              return (
                <li key={page.slug} className="doc-card">
                  <span className="doc-card-icon">
                    <Icon />
                  </span>
                  <h3>
                    <Link href={page.href}>
                      {page.short}
                      <IconArrowRight className="doc-card-arrow" />
                    </Link>
                  </h3>
                  <p>{page.description}</p>
                  {sections.length > 0 && (
                    <ul className="doc-card-sections" aria-label={`Sections of ${page.short}`}>
                      {sections.map((section) => (
                        <li key={section.id}>
                          <Link href={`${page.href}#${section.id}`}>{section.label}</Link>
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              );
            })}
          </ul>
          <p className="home-help">
            Want to help? <a href={GITHUB_LINKS.contributing}>Contributing</a> is where Social Winter of Code starts.
            Found a bug? <a href={GITHUB_LINKS.newIssue}>Report it on GitHub</a>.
          </p>
        </section>

        <section id="what-it-does" className="home-section" aria-labelledby="features-title">
          <h2 id="features-title">What it does</h2>
          <ul className="features">
            {FEATURES.map((feature) => (
              <li key={feature.image} className="feature">
                <div className="feature-media">
                  <img
                    src={withBase(`/img/${feature.image}.webp`)}
                    width={1200}
                    height={750}
                    loading="lazy"
                    decoding="async"
                    alt={feature.alt}
                  />
                </div>
                <div className="feature-text">
                  <h3>
                    <Link href={feature.href}>{feature.title}</Link>
                  </h3>
                  <p>{feature.text}</p>
                </div>
              </li>
            ))}
          </ul>
        </section>

        <section id="share" className="home-section" aria-labelledby="share-title">
          <Share />
        </section>
      </div>
    </div>
  );
}
