// Serves the built site (out/) at http://127.0.0.1:8000 to try it locally:
// `npm run build && npm run serve`. PORT changes the port. If the site was
// built with PAGES_BASE_PATH, run this with the same value.
import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'out');
const base = process.env.PAGES_BASE_PATH ?? '';
const port = Number(process.env.PORT ?? 8000);

const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.webp': 'image/webp',
  '.jpg': 'image/jpeg',
  '.png': 'image/png',
  '.gif': 'image/gif',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
};

function find(urlPath) {
  if (!urlPath.startsWith(base + '/') && urlPath !== base) return null;
  const rel = decodeURIComponent(urlPath.slice(base.length)) || '/';
  const file = path.normalize(path.join(root, rel));
  if (!file.startsWith(root)) return null;
  for (const candidate of [file, path.join(file, 'index.html')]) {
    try {
      if (statSync(candidate).isFile()) return candidate;
    } catch {}
  }
  return null;
}

createServer((req, res) => {
  const urlPath = new URL(req.url ?? '/', 'http://localhost').pathname;
  let file = find(urlPath);
  let status = 200;
  if (!file) {
    file = path.join(root, '404.html');
    status = 404;
  }
  res.writeHead(status, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' });
  createReadStream(file).pipe(res);
}).listen(port, '127.0.0.1', () => {
  console.log(`Serving out/ at http://127.0.0.1:${port}${base}/`);
});
