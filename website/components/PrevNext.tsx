// Previous and Next at the end of a docs page, in reading order: the home
// page, then the docs pages as the sidebar lists them. Styled in
// app/docs/prose.css.
import Link from 'next/link';
import { IconArrowLeft, IconArrowRight } from '@/components/icons';
import { DOC_PAGES, type DocPage } from '@/lib/site';

type Stop = Pick<DocPage, 'href' | 'short' | 'description'>;

const ORDER: Stop[] = [{ href: '/', short: 'Home', description: 'Download Pinakin and see what it does.' }, ...DOC_PAGES];

export default function PrevNext({ slug }: { slug: string }) {
  const href = DOC_PAGES.find((page) => page.slug === slug)?.href;
  const at = ORDER.findIndex((stop) => stop.href === href);
  if (at < 0) return null;
  const prev = at > 0 ? ORDER[at - 1] : undefined;
  const next = ORDER.at(at + 1);

  return (
    <nav className="prev-next" aria-label="Previous and next page">
      {prev && (
        <Link href={prev.href} className="prev-next-card" rel="prev">
          <span className="prev-next-label">
            <IconArrowLeft />
            Previous
          </span>
          <span className="prev-next-title">{prev.short}</span>
          <span className="prev-next-desc">{prev.description}</span>
        </Link>
      )}
      {next && (
        <Link href={next.href} className="prev-next-card prev-next-card--next" rel="next">
          <span className="prev-next-label">
            Next
            <IconArrowRight />
          </span>
          <span className="prev-next-title">{next.short}</span>
          <span className="prev-next-desc">{next.description}</span>
        </Link>
      )}
    </nav>
  );
}
