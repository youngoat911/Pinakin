// The version the site shows and links downloads for: the one in
// [workspace.package] in the repo's Cargo.toml, read at build time.
// Server code only: it reads a file.
import { readFileSync } from 'node:fs';
import path from 'node:path';

function readVersion(): string {
  const cargo = readFileSync(path.join(process.cwd(), '..', 'Cargo.toml'), 'utf8');
  const match = /^\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/m.exec(cargo);
  if (!match) throw new Error('No version in [workspace.package] in ../Cargo.toml');
  return match[1];
}

export const VERSION = readVersion();
