# Local verification — October 3, 2026

Verified the OperaLibre 0.4.13 release demo against the website production build.

- Frontend archive SHA-256 matches the published `SHA256SUMS.txt`. Every served release JavaScript, CSS and demo media file matches the archive byte for byte.
- Website syntax checks, isolated build regression test and static build passed (`npm run check`, `npm run test:build`, `npm run build`).
- Chromium and WebKit browser checks cover desktop (1440 × 900) and phone (390 × 844) layouts: landing assets, navigation, download destinations, overflow and demo loading.
- Release demo checks exercise actual MP3 playback and pause, EPUB chapter rendering, Follow state, saved listening progress and the wrapper's reset. The excerpt is about 127.2 seconds; WebKit reports MP3 frame padding as 127.248 seconds.
- The website retains its local fonts, content policy and API containment bootstrap. The obsolete custom source patch and build configuration were removed.

Sentence alignment remains experimental. These checks cover representative interactions, not an independent word-by-word accuracy audit. No physical device testing or hosting deployment was performed. Production response headers and behavior need verification after deployment.

Payload figures in `payload-sizes.json` were refreshed for this release. Compressed transfer is an estimate using gzip, not a measured hosting response. The local preview does not compress responses.
