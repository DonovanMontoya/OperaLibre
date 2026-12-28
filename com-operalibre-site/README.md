# OperaLibre website

Source for OperaLibre's live website at **[operalibre.com](https://operalibre.com/)**. The site introduces OperaLibre, links to app downloads and documentation, and includes an interactive audiobook and EPUB demo.

Built with plain HTML, CSS and JavaScript and a dependency-free Node.js static build. The website has no application backend, tracking or signup form.

## Local development

Requires Node.js 22 or newer.

```sh
npm run dev
```

Open http://localhost:4173. To check and preview the production output:

```sh
npm run check
npm run build
npm run preview
```

Set `PORT` to choose another local port. The preview server binds only to loopback.

Production builds fingerprint the shared CSS and JavaScript and update the top-level HTML references. This prevents cached assets from an earlier deployment from breaking the current page layout.

## Continuous integration

GitHub Actions checks pull requests and pushes to `main` with Node.js 22. It runs syntax checks, isolated build regression tests, and Chromium/WebKit smoke tests at desktop and phone widths against `dist/`. Browser failures retain traces and screenshots for seven days.

To run the same checks locally:

```sh
npm ci
npm run check
npm run test:build
npm run build
npx playwright install chromium webkit
npm run test:browser
```

Build tests verify fingerprinted assets exist, references are rewritten, identical content keeps URLs stable, and changed CSS/JavaScript gets new URLs. Browser checks cover landing images, navigation, download destinations, horizontal overflow, and demo app loading. External download URLs are checked as link destinations without contacting third-party services. Smoke tests do not verify deployed cache headers, full playback, reader synchronization, or physical Safari.

## Hosting and deployment

`amplify.yml` runs the syntax checks and static build, and selects `dist/` as the deployment artifact. No dependency installation or backend provisioning is needed. This is a static multipage website; do not add a catch-all SPA rewrite, which would hide missing assets and break demo routes.

The production website is live at [https://operalibre.com](https://operalibre.com/). Running `npm run build` only creates local files in `dist/`; it does not publish changes. Use the configured hosting workflow for deployments and verify the deployed site after each release.

The included Amplify configuration follows [AWS's build specification](https://docs.aws.amazon.com/amplify/latest/userguide/yml-specification-syntax.html).

## Product demo and assets

`public/product-demo/` uses the unmodified JavaScript, CSS and bundled Alice media from the OperaLibre 0.4.13 frontend release. The website entry page retains its local font, content policy and bootstrap to start demo mode and contain account/server requests. Alignment generation and account/server actions remain unavailable.

- Upstream: [OperaLibre 0.4.13](https://github.com/DonovanMontoya/OperaLibre/releases/tag/0.4.13)
- Release archive SHA-256: `c48c34a34c7b022168dabd41c34707eb15afea9a93ab673dbef07aeef045c03f` (verified against the release's `SHA256SUMS.txt`)
- Product license: `public/product-demo/LICENSE.md`
- Release refresh and fixture reproduction: `demo-source/README.md`

The sample is the first 127.2 seconds of Chapter I of **Alice’s Adventures in Wonderland**, narrated by **Kristen McQuillin** for LibriVox. It ends at a natural paragraph boundary after 460 mapped words, roughly two pages. The complete, unmodified Project Gutenberg EPUB retains its embedded license. Both source catalogs identify their editions as public domain in the U.S.; status elsewhere can differ. See [source credits](public/media-credits.html) and `public/product-demo/demo/alice/provenance.json` for exact download URLs, trim boundaries and hashes.

The deployed assets are static: a 64 kbps MP3, EPUB and version 2 sentence map. No models, original full recording, alignment runtime or backend are shipped. The precomputed map was generated locally with Echogarden 3.3.0 `dtw-ra` and Whisper `small.en`. Sentence following remains experimental. Eleven sentences and 460 word timings cover only the excerpt. Progress is saved in browser local storage and the wrapper offers a repeatable reset; the release’s profile activity is sample data.

The landing page's product images are unretouched captures in `public/assets/screens/`. The phone screens come from the native iPhone app (1.3.0) in the iOS Simulator; the desktop library and player screens come from the web app in WebKit. Those captures used one scratch OperaLibre server holding the Alice excerpt and the opening chapters of five other public-domain LibriVox recordings. The desktop reader is captured from the bundled 0.4.13 web demo in its full-page layout, with the paper theme and sentence following active. The device bezel and Dynamic Island are drawn in CSS; simulator captures do not include them. The six covers are original artwork. `demo-source/README.md` lists the recordings and the capture steps. There are no Android captures yet.

The cover is original SVG artwork and the icon uses existing OperaLibre assets. The site and embedded demo share a self-hosted Fraunces WOFF2 font with the original TrueType file as a fallback. Both use the [SIL Open Font License](public/assets/FONT-LICENSE.txt).

The static build copies both files. To regenerate the WOFF2 from this directory, use fontTools 4.57.0 with Brotli 1.1.0.

```python
from fontTools.ttLib import TTFont

font = TTFont('public/assets/fraunces.ttf', recalcTimestamp=False)
font.flavor = 'woff2'
font.save('public/assets/fraunces.woff2')
```

## Content verification and maintenance

Feature/platform copy was checked against the local README, installation and usage docs and the [public repository](https://github.com/DonovanMontoya/OperaLibre) on October 3, 2026. Published documentation links returned successfully. The latest release API reports 0.4.13 and an unsigned Android APK. The [TestFlight public page](https://testflight.apple.com/join/x69Ffa33) displayed an invitation to join the OperaLibre beta; device eligibility and actual build installation are not guaranteed by a public-page check.

The iPhone and iPad app is available on the [App Store](https://apps.apple.com/app/operalibre/id6792065037), verified October 3, 2026. TestFlight is the separate beta channel. Android APKs are bundled with GitHub releases; the current 0.4.13 asset is unsigned and requires signing before installation.

When updating the site, recheck the App Store listing, TestFlight invitation, platform releases, docs links and feature claims. Keep sentence alignment labeled experimental. Libby integration is not offered. Do not describe the software as commercially unrestricted or advertise a Play Store listing. Keep canonical and social URLs pointed at `https://operalibre.com/`.

Before deploying changes, check desktop/mobile navigation, keyboard focus, command-copy, demo playback/reader/reset and reduced-motion behavior on a deployment preview. Verify the demo's blob/data media and companion frames against the deployed response headers, then confirm the affected behavior on the live website after deployment.
