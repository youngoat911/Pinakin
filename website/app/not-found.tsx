// The page for an address the site doesn't have (404.html in the export).
import type { Metadata } from 'next';
import Link from 'next/link';
import { IconSearch } from '@/components/icons';
import SearchButton from '@/components/shell-search-button';

export const metadata: Metadata = { title: 'Page not found' };

export default function NotFound() {
  return (
    <div className="page page--center">
      <div className="page-main not-found">
        <p className="pill">404</p>
        <h1>Page not found</h1>
        <p className="not-found-lead">There is no page at this address. It may have moved when the docs were rearranged.</p>
        <div className="not-found-actions">
          <Link className="btn btn-primary" href="/">
            Home
          </Link>
          <Link className="btn btn-secondary" href="/docs/install/">
            Install
          </Link>
          <SearchButton className="btn btn-ghost">
            <IconSearch />
            Search
          </SearchButton>
        </div>
      </div>
    </div>
  );
}
