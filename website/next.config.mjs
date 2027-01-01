// Pinakin's website is static files (output: 'export'), served by GitHub
// Pages at https://youngoat911.github.io/Pinakin/. The workflow sets
// PAGES_BASE_PATH=/Pinakin (the repository's name, capital P included:
// Pages paths are case-sensitive); leave it unset to try the site at the
// root of a local server.
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const basePath = process.env.PAGES_BASE_PATH ?? '';

/** @type {import('next').NextConfig} */
const config = {
  output: 'export',
  basePath,
  trailingSlash: true,
  images: { unoptimized: true },
  // Plain <img> and <a> tags and the search index need the base path too.
  env: { NEXT_PUBLIC_BASE_PATH: basePath },
  turbopack: { root: path.dirname(fileURLToPath(import.meta.url)) },
  reactStrictMode: true,
  // `next dev` would otherwise write an AGENTS.md here.
  agentRules: false,
  experimental: {
    agentUpgrade: false,
    // One worker for the static pages: the site is small, and this keeps
    // the build light on a laptop.
    cpus: 1,
    workerThreads: false,
  },
};

export default config;
