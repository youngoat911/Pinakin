// A docs page: Install, Use Pinakin or AI agents, made from the files in
// docs/ that DOC_PAGES names (lib/site.ts).
import type { Metadata } from 'next';
import Link from 'next/link';
import { Fragment } from 'react';
import PrevNext from '@/components/PrevNext';
import Toc from '@/components/Toc';
import { IconGithub } from '@/components/icons';
import { getDocPage } from '@/lib/docs';
import { DOC_PAGES, GITHUB_LINKS, SITE_NAME, SITE_URL, blobUrl, editUrl } from '@/lib/site';
import { VERSION } from '@/lib/version';
import '../prose.css';

type Props = { params: Promise<{ slug: string }> };

export const dynamicParams = false;

export function generateStaticParams() {
  return DOC_PAGES.map((page) => ({ slug: page.slug }));
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { slug } = await params;
  const { page } = getDocPage(slug);
  const url = SITE_URL + page.href;
  return {
    title: page.title,
    description: page.description,
    alternates: { canonical: url },
    openGraph: {
      url,
      title: page.title,
      description: page.description,
      type: 'article',
      siteName: SITE_NAME,
      images: [
        {
          url: `${SITE_URL}/img/card.jpg`,
          width: 1200,
          height: 630,
          alt: 'The Pinakin logo, a bow and arrow, with the words MCP for AI agents, Linux and Wayland, MIT or Apache-2.0.',
        },
      ],
    },
  };
}

export default async function DocsPage({ params }: Props) {
  const { slug } = await params;
  const { page, html, headings } = getDocPage(slug);
  const files = page.sources.map((source) => `docs/${source.file}`);

  return (
    <div className="page">
      <article className="page-main">
        <header className="doc-header">
          <nav aria-label="Breadcrumb" className="breadcrumbs">
            <ol>
              <li>
                <Link href="/">Home</Link>
              </li>
              <li aria-current="page">
                <span className="breadcrumbs-sep" aria-hidden="true">
                  ›
                </span>
                {page.short}
              </li>
            </ol>
          </nav>
          <h1>{page.title}</h1>
          <p className="doc-lead">{page.description}</p>
          <div className="doc-meta">
            <span className="pill">Version {VERSION}</span>
            <a className="doc-edit" href={editUrl(files[0])}>
              <IconGithub />
              Edit on GitHub
            </a>
          </div>
        </header>

        <Toc headings={headings} variant="inline" />

        <div className="prose" dangerouslySetInnerHTML={{ __html: html }} />

        <footer className="doc-footer">
          <p>
            This page is made from{' '}
            {files.map((file, index) => (
              <Fragment key={file}>
                {index > 0 && (index === files.length - 1 ? ' and ' : ', ')}
                <a href={blobUrl(file)}>{file}</a>
              </Fragment>
            ))}
            .
          </p>
          <p>
            Something wrong or unclear? <a href={GITHUB_LINKS.newIssue}>Open an issue</a>.
          </p>
        </footer>

        <PrevNext slug={slug} />
      </article>

      <aside className="page-aside">
        <Toc headings={headings} variant="aside" />
      </aside>
    </div>
  );
}
