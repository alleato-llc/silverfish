# CLAUDE.md

This is the `web/` part of the silverfish repo: the landing page. The tool it
advertises is the Rust workspace at the repo root (see the top-level
[CLAUDE.md](../CLAUDE.md)).

## What this is

A static [Astro](https://astro.build/) 5 site with the `@astrojs/preact`
integration and TypeScript, mirroring katydid's site (and through it the
foxtrot and dorado sites): same stack, same theme-toggle pattern, same
stylesheet and class names, so the sites read as one family.

- `astro.config.mjs` sets `build: { format: "file" }` so routes emit flat
  `name.html` files for static hosts.
- `src/layouts/Layout.astro` is the shared shell. An inline script resolves
  the theme before first paint: a stored choice
  (`localStorage["silverfish-theme"]`) wins, otherwise it follows the system
  and keeps following it until the user picks.
- `src/components/ThemeToggle.tsx` is a Preact island (`client:load`) that
  flips and persists the theme. It is the only script on the page.
- `src/styles/global.css` is katydid's, which is dorado's palette value for
  value. If dorado's palette changes, change it here too. Only the `.limits`
  rule at the end and the screenshot frame's width and aspect ratio (the
  captures are 1620 x 1038) are this site's own.
- `src/pages/index.astro` is the page. Its content is data at the top of the
  file (frontends, formats, safety, strips, oracles, limits) rendered by the
  markup below.
- `public/favicon.svg` is the icon, a silverfish in plain SVG, shown beside
  the wordmark too.
- `public/screenshots/` holds the four window captures, written by
  `../scripts/screenshots.sh`: the tags and an unsaved edit, each light and
  dark. CSS shows the one matching the page theme (`.shot-light` /
  `.shot-dark`). They are rendered headless (the GUI's `shot` example, iced's
  software renderer), of a sample photograph the repository draws
  (`crates/silverfish-fixtures/examples/sample.rs`) with made-up metadata.
  Never capture a third-party image, such as a corpus file, for the page.

## Conventions

- No em dashes anywhere.
- The copy is persuasive but truthful. No invented numbers: the oracle
  counts (93 IPTC values, 868 XMP values against ExifTool, 819 against
  Adobe's toolkit, 26 files edited, the 27-file corpus) come from the
  repository's own tests; re-run them and update the page if they change.
  The command-line and terminal samples are real output on the sample
  photograph.
- State the limits plainly (the `limits` list): Canon only and read only for
  MakerNotes, Extended XMP not written, no IPTC in PNG or WebP, not released.
- Keep the stack minimal: Astro + Preact + TypeScript. Do not add a UI
  framework or dependencies without asking first.
- `REPO` in `src/pages/index.astro` is the single source for the repository
  URL; update it there once the repository is published.

## Deploy

A push to `main` that touches `web/` (or `salpa.yaml`, or the workflow)
deploys the page to `silverfish.alleato.dev`: `.github/workflows/deploy-site.yml`
runs `salpa deploy`, which builds `web/`, syncs `web/dist` to the bucket and
invalidates CloudFront, as `../salpa.yaml` says. The bucket, the CDN and the
deploy role are provisioned in the infrastructure repo
(`nycjv321-infrastructure`, `projects/silverfish`).

## Verify

```
npm install
npm run build
```

A successful `npm run build` (static output in `dist/`) is the check. Then
look at it in both themes and at a phone width: a rendered page is the one
artifact no build step inspects.
