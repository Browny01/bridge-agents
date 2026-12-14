# Bridge wiki site

A [Fumadocs](https://fumadocs.dev) site (Next.js static export) that publishes the Markdown in `../../wiki` to https://wiki.bridge-agents.com. The Markdown stays the single source of truth. This app is self-contained: it has its own `package.json` and lockfile and is excluded from the root npm workspaces.

```sh
cd apps/wiki
npm ci
npm run dev      # sync ../../wiki, watch it, and serve at http://localhost:3000
npm run build    # sync, then static export to ./out
npm run check    # fail on broken internal links or images in ./out
npm run deploy   # build, then wrangler deploy to the bridge-wiki Worker
```

- `scripts/sync-content.mjs` copies `../../wiki` into the git-ignored `.content/docs` (README becomes the home page, the first `# Heading` becomes the title, `.md` links become site links, the sidebar comes from `wiki/SUMMARY.md`) and copies `wiki/images` to `public/images`. It fails on a missing link target or a page missing from `SUMMARY.md`.
- Search is Orama static search: the index is `out/search.json`, loaded in the browser.
- `wrangler.jsonc` deploys `./out` as a static-assets Worker named `bridge-wiki`, attached to the custom domain `wiki.bridge-agents.com`.
- `.github/workflows/wiki.yml` builds on pull requests and deploys on pushes to `master` when the `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets are set.
