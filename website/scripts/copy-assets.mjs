// Copies files the site shows from the rest of the repo into public/, so
// there is one copy of each in git: the showcase GIF, the app's icon and the
// fonts' licence. `npm run dev` and `npm run build` run this first.
import { copyFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const site = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const repo = path.join(site, '..');

const copies = [
  ['media/pinakin-showcase.gif', 'public/media/pinakin-showcase.gif'],
  ['app/src-tauri/icons/src/icon.svg', 'public/icon.svg'],
  ['website/fonts/OFL.txt', 'public/fonts/OFL.txt'],
];

for (const [from, to] of copies) {
  const target = path.join(site, to);
  mkdirSync(path.dirname(target), { recursive: true });
  copyFileSync(path.join(repo, from), target);
}
console.log(`Copied ${copies.length} files into public/.`);
