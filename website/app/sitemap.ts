// /sitemap.xml: the home page and the docs pages.
import type { MetadataRoute } from 'next';
import { DOC_PAGES, SITE_URL } from '@/lib/site';

export const dynamic = 'force-static';

export default function sitemap(): MetadataRoute.Sitemap {
  return [{ url: `${SITE_URL}/` }, ...DOC_PAGES.map((page) => ({ url: SITE_URL + page.href }))];
}
