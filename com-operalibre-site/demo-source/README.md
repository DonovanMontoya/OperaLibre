# Public-domain readalong fixture

The website serves the built-in offline demo from OperaLibre 0.4.13 (`2ae15a0008a0652308ca3876bea7e423a74a9bbf`). Its release JavaScript, CSS and Alice media are copied unchanged. The website builds by copying the bundled frontend, so hosting does not compile OperaLibre or generate maps.

## Media

Exact URLs, SHA-256 hashes, narrator attribution and rights notes are in `../public/product-demo/demo/alice/provenance.json`. The full unmodified Gutenberg EPUB includes its own license. `chapter1.txt` is the chapter's extracted narration text, retaining punctuation and excluding asterisk separators.

The deployed audio spans original recording timestamps 16.35–143.55: 127.2 seconds. It ends after the paragraph about the orange marmalade jar. Only this short MP3, the ebook, cover and excerpt map are shipped.

## Generate the map locally

Use a separate working directory with Node, Python and ffmpeg. Download the original MP3 from the provenance URL. Install Echogarden 3.3.0 (the version pinned by OperaLibre's readalong-sync addon) and its model dependencies. Model download is only needed locally.

```sh
ffmpeg -i wonderland_ch_01_64kb.mp3 -ss 16.35 -to 632.15 -c:a libmp3lame -b:a 64k alignment-chapter.mp3
npx echogarden@3.3.0 align alignment-chapter.mp3 /absolute/path/to/demo-source/chapter1.txt aligned.json --engine=dtw-ra --recognition.engine=whisper --recognition.whisper.model=small.en --language=en
python3 /absolute/path/to/demo-source/create-map.py --timeline aligned.json --text /absolute/path/to/demo-source/chapter1.txt --output alice.sync.json --until 127.2
ffmpeg -i wonderland_ch_01_64kb.mp3 -ss 16.35 -to 143.55 -c:a libmp3lame -b:a 64k -metadata title='Down the Rabbit-Hole — excerpt' -metadata artist='Kristen McQuillin' -metadata album="Alice's Adventures in Wonderland" alice-demo.mp3
```

The initial map aligned the full first chapter, then kept the 11 sentences ending within the short excerpt. It contains 460 word timings and uses the EPUB's exact chapter href. Generation timestamps and model output can vary; inspect audible sentence boundaries before replacing the served map and refresh provenance hashes. Sentence alignment remains experimental.

## Refresh the release demo

Download `operalibre-0.4.13-frontend.zip` and `SHA256SUMS.txt` from the release linked in the root README. Verify the archive SHA-256 before extracting it. Replace `public/product-demo/assets/` and `public/product-demo/demo/` with the release's `web/assets/` and `web/demo/`, and copy `web/VERSION.txt` and the archive's `LICENSE.md`.

Update the module and stylesheet references in `public/product-demo/index.html` to match the release's `web/index.html`. Retain the website's demo bootstrap, local font stylesheet and content policy. Update the wrapper's version, release provenance and payload figures. No source patch or custom frontend build is needed.

Run the website checks and verify playback, EPUB reading, Follow and reset at desktop and phone sizes. The wrapper intercepts API requests and holds them within the demo.

## Website screenshots

The landing page's phone, desktop library and desktop player images are captures of the real apps against a scratch server. The desktop reader uses the bundled 0.4.13 web demo. The scratch library is not deployed.

### Library

`screenshot-library.sh <folder>` builds the library: the website's Alice excerpt with its EPUB and sentence map, plus the opening chapters of five solo LibriVox recordings downloaded from the Internet Archive. Each item's catalog page marks it public domain. Covers in `screenshot-covers/` are original artwork.

| Book | Reader | Internet Archive item |
| --- | --- | --- |
| Pride and Prejudice | Karen Savage | `pride_prejudice_krs_librivox` |
| Frankenstein (1818) | Cori Samuel | `frankenstein_cs_librivox` |
| Treasure Island | Adrian Praetzellis | `treasure_island_ap_librivox` |
| The Adventures of Sherlock Holmes | Ruth Golding | `adventures_sherlock_holmes_rg_librivox` |
| Moby-Dick | Stewart Wills | `moby_dick_librivox` |

### Server

Run an OperaLibre server with its own config, data folder and port; never point it at a real library or data folder. The iPhone app refuses loopback addresses, so the server has to listen on the Mac's private LAN address: use `deployment_mode = lan` with `host` set to that address, create the owner account straight away, and stop the server when the captures are done.

Set `web_dist_dir` to a built web app for the desktop captures. To show sentence following from the Alice sidecar map without installing the aligner, point `alignment_cli_path` at any existing file; the server treats a configured path as an installed, enabled add-on and no alignment is run.

### iPhone

Install a simulator build of the app on a fresh simulator, set a clean status bar (`xcrun simctl status_bar <udid> override --time 9:41 --batteryState charged --batteryLevel 100 --cellularBars 4`), connect to the server and play a few books partway so Continue Reading fills in. Capture with `xcrun simctl io <udid> screenshot`:

- `ios-shelf`: Shelf tab
- `ios-book` and `ios-book-downloaded`: the Alice book page, before and after Download
- `ios-player`: Reading tab while Alice plays
- `ios-playback` and `ios-sleep-timer`: the speed and sleep timer sheets
- `ios-reader`: Read along with Follow on, while playing

Convert each with `cwebp -q 86 -resize 804 0`.

### Desktop

`capture-desktop.mjs` signs in to the same server in WebKit and writes `desktop-book`, `desktop-player` and `desktop-reader`. It borrows Playwright from an OperaLibre checkout and needs `cwebp`; its header lists the environment variables. If a release renames a control, update the button names in the script. `public/assets/social-preview.jpg` is `desktop-player` scaled to 1200 × 750.

The current `desktop-reader.webp` was refreshed from `/product-demo/` at a 1440 × 900 viewport. Open Alice, choose **Open reader**, then **Listen while you read** and **Follow**. Set **Appearance → Paper**, close the appearance panel, and seek to about 24 seconds so the second paragraph is highlighted. Save the browser capture (1280 × 800) and convert it with `cwebp -q 90` without resizing. This shows the full-page reader, chapter contents, follow controls and bottom playback bar.
