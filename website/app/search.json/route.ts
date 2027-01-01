// /search.json: every section of the site as plain text, for the search
// dialog. Written once at build time.
import { getSearchIndex } from '@/lib/docs';

export const dynamic = 'force-static';

export function GET() {
  return Response.json(getSearchIndex());
}
