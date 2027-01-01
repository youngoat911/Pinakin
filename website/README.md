# Pinakin's website

The home page, the downloads and the docs, at
<https://youngoat911.github.io/Pinakin/>. It's a Next.js site exported as
static files: no server, no analytics, nothing loaded from other sites.
[D124](../docs/decisions.md) has the reasons.

There are four pages. The docs pages are made at build time from the
Markdown in [docs/](../docs), so the docs are written in one place and read
the same on GitHub:

| Page | Made from |
| --- | --- |
| `/` | `app/page.tsx`: what Pinakin is, the tour (the showcase GIF), the distro picker, sharing |
| `/docs/install/` | `docs/install.md` |
| `/docs/usage/` | `docs/usage.md`, then `docs/compositors.md` as its last section |
| `/docs/agents/` | `docs/mcp.md`, then `docs/privacy.md` as its last section |

The other files in `docs/` are for contributors and maintainers: links to
them go to GitHub, as do links to files outside `docs/`, such as
`../README.md`.

| Where | What it is |
| --- | --- |
| `lib/site.ts` | The site's address, the pages and the files each is made from, links to GitHub |
| `lib/docs.ts` | Markdown to pages: headings, links, code blocks, the search index |
| `lib/distros.ts` | The distros in the picker, and each package's command and link |
| `lib/version.ts` | The version, read from `Cargo.toml` at build time |
| `app/` | The layout, the home page, the docs pages, `search.json`, the sitemap |
| `app/tokens.css` | Every colour, font and size, for the light and the dark theme |
| `components/` | The sidebar, search (Ctrl+K), "On this page", copy buttons, the picker, sharing |
| `fonts/` | Space Grotesk, Inter and JetBrains Mono, cut down to Latin, with their licence |
| `public/img/` | Stills from the showcase video, for the tiles, the poster and the link preview |
| `scripts/copy-assets.mjs` | Copies the GIF, the app's icon and the fonts' licence into `public/` |
| `scripts/serve.mjs` | Serves the built site on your computer |

## Look at it on your computer

With Node.js 20.9 or newer, once:

```sh
cd website
npm ci
```

Then `npm run dev` and open <http://localhost:3000>: changes show as you
save. To try the site as it is published, `npm run build` then `npm run
serve`, and open <http://127.0.0.1:8000>. A link between the docs to a page
or heading that doesn't exist stops the build, here and in CI.

## Adding a page

Write it in `docs/` as usual, and add it to `DOC_PAGES` in `lib/site.ts`,
either as a page of its own or as one more section of a page.

## Publishing

The Website workflow builds the site on every pull request that changes
the docs or the site, and publishes it on every push to `main` that does.
GitHub Pages must be set to "GitHub Actions" once, in Settings › Pages ›
Source. The workflow sets `PAGES_BASE_PATH=/Pinakin`, as Pages serves the
site under that path.

The version comes from `Cargo.toml`, so a release needs no change here.
The home page's download links work once the release is published. When
the list of distros changes, change it in `lib/distros.ts` too
([releasing.md](../docs/releasing.md) lists every place). When the
showcase video changes, cut new stills for `public/img/` from it.

The npm packages are pinned in `package.json` and `package-lock.json`.
