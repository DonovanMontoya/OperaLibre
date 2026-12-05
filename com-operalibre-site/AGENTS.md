# Repository Guidelines

## Project Structure & Module Organization

OperaLibre's marketing website uses plain HTML, CSS, JavaScript, and a dependency-free static build.

- `public/`: editable pages, shared `styles.css`, and browser logic in `app.js`.
- `public/assets/`: fonts, icons, and product screenshots.
- `public/product-demo/`: bundled upstream release and website-specific demo bootstrap. Follow `demo-source/README.md` when refreshing it; avoid hand-editing release bundles.
- `demo-source/`: capture scripts, fixture provenance, and verification notes.
- `scripts/`: build and local server utilities; `dist/` is generated output.
- `tests/`: build regressions and browser tests; the repository's `.github/workflows/website.yml` defines CI.

## Build, Test, and Development Commands

Use Node.js 22 or newer. Run `npm ci` to install development dependencies.

- `npm run dev`: serve `public/` at localhost:4173; set `PORT` to change ports.
- `npm run check`: syntax-check maintained JavaScript entrypoints.
- `npm run test:build`: run isolated Node.js build regression tests.
- `npm run build`: recreate `dist/` and fingerprint shared CSS/JavaScript.
- `npm run preview`: serve the production output locally.
- `npx playwright install chromium webkit`: install browser test dependencies.
- `npm run test:browser`: test production output; build first. Playwright starts its own preview server on port 4173.

## Coding Style & Naming Conventions

Match existing two-space indentation. Use ES modules, single-quoted JavaScript strings, semicolons, and descriptive camelCase identifiers. Use kebab-case CSS classes and descriptive HTML filenames. Preserve semantic markup, keyboard navigation, focus states, and reduced-motion behavior. No formatter or linter is configured; `check` validates syntax.

## Testing Guidelines

Use `node:test` for `tests/*.test.mjs` and Playwright for `tests/browser/*.spec.mjs`. Describe observable behavior in test names. Cover relevant build, navigation, asset, or demo regressions. Browser projects exercise Chromium and WebKit at desktop and mobile sizes. No numeric coverage threshold is configured. Run the CI command sequence above before submitting functional changes; browser failures retain traces and screenshots.

## Commit & Pull Request Guidelines

Recent commits use `feat:`, `fix:`, and `chore:` prefixes. Use focused commits and branches such as `fix/demo-navigation`. Preserve the configured author and signing identity. PRs should describe the change, link relevant issues, report checks, and include screenshots for visible changes.

## Hosting & Assets

Keep asset licenses and provenance intact. Amplify publishes `dist/`; do not add a catch-all SPA rewrite. Publishing, redeployment, and DNS changes require explicit authorization.

## Documentation Maintenance

Update `README.md` when documented behavior, commands, configuration, or versions change. When upgrading the demo's server/frontend version, reconcile README version claims with the bundled release and update relevant `demo-source/` documentation in the same change.
