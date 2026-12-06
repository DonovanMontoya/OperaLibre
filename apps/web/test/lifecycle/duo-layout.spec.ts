import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import type { DeviceFoldState } from '../../src/deviceFold';
import { library } from '../performance/fixtures';
import { readStylesheet } from '../readStyles';

const site = useViteServer();

for (const reset of ['Undo move', 'Restart this shelf'] as const) {
  test(`Shelf Sort hints remain legal after ${reset}`, async ({ page }) => {
    await page.addInitScript(() => {
      const stacks = [[1, 0, 1, 0], [1, 0, 1, 3], [0, 3, 3, 2], [2, 3, 2, 2], [], []];
      localStorage.setItem('operalibre.games.enabled', 'true');
      localStorage.setItem('operalibre.games.shelf-sort', JSON.stringify({
        level: 1, start: stacks, stacks, history: []
      }));
    });
    const user = { id: 'game-owner', username: 'Game owner', isAdmin: true, isOwner: true,
      allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
    await page.route('**/api/**', async route => {
      const path = new URL(route.request().url()).pathname;
      let body: unknown = [];
      if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
      else if (path === '/api/auth/me') body = user;
      else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
      else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
      await route.fulfill({ json: body });
    });
    await page.goto(`${site.url}test/duo-shell.html`);
    await page.waitForFunction(() => !document.querySelector('.native-launch-cover'));
    await page.getByRole('button', { name: 'Games', exact: true }).click();
    await page.getByRole('tab', { name: 'Shelf Sort', exact: true }).click();
    const game = page.getByRole('region', { name: 'Shelf Sort game' });
    const stack = (number: number) => game.getByRole('button', { name: new RegExp(`^Stack ${number},`) });
    await game.getByRole('button', { name: 'Show a hint' }).click();
    await stack(4).click();
    await stack(6).click();
    await game.getByRole('button', { name: reset, exact: true }).click();
    await stack(3).click();
    await stack(6).click();
    await expect(game.locator('.match-score strong')).toHaveText('1');

    await game.getByRole('button', { name: 'Show a hint' }).click();
    const hint = (await game.locator('.game-message').innerText()).match(/from stack (\d+) to stack (\d+)/);
    if (!hint) throw new Error('Expected a hint naming source and destination stacks');
    await stack(Number(hint[1])).click();
    await stack(Number(hint[2])).click();
    await expect(game.locator('.match-score strong')).toHaveText('2');
  });
}

for (const width of [768, 1194]) {
  test(`iPad Shelf's arriving index and reading page meet at the spine at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 834 });
    const stylesheet = readStylesheet(new URL('../../src/styles.css', import.meta.url));
    await page.route('http://localhost/shelf-transition-fixture', route => route.fulfill({ contentType: 'text/html', body: `<html class="native-app platform-ios"><head><style>${stylesheet}</style></head><body>
      <style>
        .index, .page { position: absolute; height: 834px; animation-duration: 440ms;
          animation-timing-function: cubic-bezier(.32, .72, 0, 1); animation-fill-mode: both; }
        .index { width: var(--verso-w); animation-name: shelf-slide-back; }
        .page { left: var(--verso-w); width: calc(100vw - var(--verso-w)); animation-name: shelf-page-on; }
      </style>
      <div class="index">Arriving index controls</div>
      <div class="page">Reading controls</div>
    </body></html>` }));
    await page.goto('http://localhost/shelf-transition-fixture');

    const samples = await page.evaluate(async () => {
      // Exercise the production keyframes on visible surfaces so the test
      // can sample every frame without depending on snapshot capture support.
      const animations = document.getAnimations();
      animations.forEach(animation => animation.pause());
      const style = (selector: string) => getComputedStyle(document.querySelector(selector)!);
      const result = [];
      for (const time of [0, 110, 220, 330, 440]) {
        animations.forEach(animation => { animation.currentTime = time; });
        const index = style('.index');
        const player = style('.page');
        result.push({
          viewportWidth: innerWidth,
          versoWidth: parseFloat(index.width),
          indexRight: parseFloat(index.width) + new DOMMatrix(index.transform).m41,
          playerLeft: parseFloat(player.left) + new DOMMatrix(player.transform).m41
        });
      }
      return result;
    });

    // The outgoing wall is not clipped between them (it is dropped, or
    // on the iPad faded, at the start), so the strip they close is paper.
    // They start at the screen's edges, travel the same share of their way
    // on the same curve, never cross, and meet at the spine.
    const start = samples[0];
    expect(start.indexRight).toBeCloseTo(0, 1);
    expect(start.playerLeft).toBeCloseTo(start.viewportWidth, 1);
    for (const sample of samples) {
      expect(sample.indexRight).toBeLessThanOrEqual(sample.playerLeft + 0.1);
      expect(sample.indexRight / sample.versoWidth)
        .toBeCloseTo((sample.viewportWidth - sample.playerLeft) / (sample.viewportWidth - sample.versoWidth), 3);
    }
    const end = samples[samples.length - 1];
    expect(end.indexRight).toBeCloseTo(end.versoWidth, 1);
    expect(end.playerLeft).toBeCloseTo(end.versoWidth, 1);
  });
}

for (const entry of ['Listening', 'book details'] as const) {
  test(entry === 'Listening' ? 'iPad Listening switches from the full Shelf immediately' : 'iPad book details keep the full Shelf until the transition captures it', async ({ page }) => {
    await page.setViewportSize({ width: 1194, height: 834 });
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'userAgent', { value: 'iPad' });
    });
    const books = library(3);
    const user = { id: 'shelf-owner', username: 'Shelf owner', isAdmin: true, isOwner: true,
      allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
    await page.route('**/api/**', async route => {
      const path = new URL(route.request().url()).pathname;
      let body: unknown = [];
      if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
      else if (path === '/api/auth/me') body = user;
      else if (path === '/api/books') body = books;
      else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
      else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
      await route.fulfill({ json: body });
    });
    await page.goto(`${site.url}test/duo-shell.html`);
    await expect(page.locator('.book-row')).toHaveCount(3);
    const shell = page.locator('main.native-shell');
    await expect(shell).toHaveClass(/shelf-library/);
    await page.waitForFunction(() => !document.querySelector('.native-launch-cover'));

    // WebKit takes the old snapshot asynchronously. Hold that boundary so a
    // route or selection that paints ahead of the snapshot is observable.
    await page.evaluate(() => {
      const state = window as typeof window & { captureShelf?: () => Promise<void>; captures?: number };
      state.captures = 0;
      document.startViewTransition = (update) => {
        state.captures!++;
        let finish!: () => void;
        const finished = new Promise<void>(resolve => { finish = resolve; });
        state.captureShelf = async () => {
          await (update as () => void | Promise<void>)();
          finish();
        };
        return { finished, ready: Promise.resolve(), updateCallbackDone: Promise.resolve(), skipTransition() {} } as ViewTransition;
      };
    });
    if (entry === 'Listening') {
      await page.getByRole('button', { name: 'Listening', exact: true }).click();
    } else {
      await page.locator('.book-row').first().click();
      await expect(shell).toHaveClass(/tab-shelf/);
      await expect(shell).toHaveClass(/shelf-library/);
      await expect(shell).not.toHaveClass(/library-book-open/);
      await expect(page.locator('.player-pane')).toBeHidden();
      expect((await page.locator('.library-pane').boundingBox())!.width).toBeGreaterThan(1100);
      await page.evaluate(async () => {
        await (window as typeof window & { captureShelf: () => Promise<void> }).captureShelf();
      });
    }

    await expect(shell).toHaveClass(/shelf-split/);
    await expect(page.locator('.player-pane')).toBeVisible();
    expect(await page.evaluate(() => (window as typeof window & { captures: number }).captures)).toBe(entry === 'Listening' ? 0 : 1);
    await expect(shell).toHaveClass(entry === 'Listening' ? /tab-reading/ : /library-book-open/);
    if (entry === 'book details') await expect(page.locator('.book-heading')).toContainText(books[0].title);
  });
}

test('regular portrait iPhone gives the player transport stronger emphasis', async ({ page }) => {
  await page.setViewportSize({ width: 430, height: 932 });
  const stylesheet = readStylesheet(new URL('../../src/styles.css', import.meta.url));
  await page.setContent(`<html class="native-app"><head><style>${stylesheet}</style></head><body>
    <main class="native-shell">
      <section class="player-pane has-native-player native-player-view-now fit-playback">
        <div class="native-now-playing">
          <div class="native-now-half native-now-lead"><div class="native-now-artwork"></div></div>
          <div class="native-now-half native-now-controls">
            <div class="native-now-timeline"></div>
            <div class="native-now-transport">
              <button class="native-now-chapter"><svg></svg><span>Restart</span></button>
              <button class="native-now-seek"><svg></svg><span>15s</span></button>
              <button class="native-now-play" aria-label="Play"><svg></svg></button>
              <button class="native-now-seek"><svg></svg><span>30s</span></button>
              <button class="native-now-chapter"><svg></svg><span>Next</span></button>
            </div>
            <div class="native-now-utility"><button><svg></svg><span>Details</span></button></div>
          </div>
        </div>
      </section>
    </main>
  </body></html>`);

  await expect(page.locator('.native-now-play')).toHaveCSS('width', '96px');
  await expect(page.locator('.native-now-play')).toHaveCSS('height', '96px');
  await expect(page.locator('.native-now-seek').first()).toHaveCSS('width', '56px');
  await expect(page.locator('.native-now-seek').first()).toHaveCSS('height', '64px');
  await expect(page.locator('.native-now-utility button')).toHaveCSS('min-height', '58px');

  // A folded Duo is still phone-sized, but uses its own tuned composition.
  await page.evaluate(() => { document.documentElement.dataset.foldPosture = 'closed'; });
  await expect(page.locator('.native-now-play')).toHaveCSS('width', '92px');
});

test('cover-screen transport stays inside its rail as Now Playing consumes space', async ({ page }) => {
  await page.setViewportSize({ width: 466, height: 678 });
  await page.setContent(`<html class="native-app side-rail"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><main class="native-shell tab-shelf has-mini-player">
    <aside class="mini-player" aria-label="Mini player">
      <button class="mini-cover-button" aria-label="Open current book">Book</button>
      <button class="mini-meta">Book title</button>
      <div class="mini-progress">Progress</div>
      <div class="mini-actions">
        <button class="mini-chapter">Chapter</button>
        <button class="mini-seek" aria-label="Rewind">15</button>
        <button class="mini-play" aria-label="Pause">Pause</button>
        <button class="mini-seek" aria-label="Forward">30</button>
      </div>
    </aside></main></body></html>`);
  // The capsule eases up into its slot; its bounds are the slot's once it rests.
  await page.locator('.mini-player').evaluate(player => Promise.all(player.getAnimations().map(animation => animation.finished)));
  const minTouchTarget = 44 - 0.01; // Allow for subpixel geometry in browser bounds.
  for (const [height, controls] of [[216, 'full'], [180, 'transport'], [164, 'transport'], [100, 'play'], [60, 'play'], [216, 'full']] as const) {
    await page.evaluate(({ height, controls }) => {
      const root = document.documentElement;
      root.dataset.railControls = controls;
      root.style.setProperty('--rail-x', '382px');
      root.style.setProperty('--rail-width', '84px');
      root.style.setProperty('--rail-bottom', '390px');
      root.style.setProperty('--rail-top', `${390 - height}px`);
    }, { height, controls });
    const player = await page.getByRole('complementary', { name: 'Mini player' }).boundingBox();
    expect(player!.x).toBeGreaterThanOrEqual(382);
    expect(player!.y).toBeGreaterThanOrEqual(390 - height);
    expect(player!.y + player!.height).toBeLessThanOrEqual(390);
    for (const button of await page.locator('.mini-player button:visible').all()) {
      const box = (await button.boundingBox())!;
      expect(box.width).toBeGreaterThanOrEqual(minTouchTarget);
      expect(box.height).toBeGreaterThanOrEqual(minTouchTarget);
      expect(box.y).toBeGreaterThanOrEqual(player!.y);
      expect(box.y + box.height).toBeLessThanOrEqual(player!.y + player!.height);
    }
    await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    await expect(page.locator('.mini-cover-button')).toBeVisible({ visible: controls === 'full' });
    await expect(page.getByRole('button', { name: 'Rewind', exact: true })).toBeVisible({ visible: controls !== 'play' });
  }

  // Rotating the closed device the other way mirrors UIKit's tab column.
  // The same compact transport follows it instead of falling back to a
  // full-width ribbon across the shelf.
  await page.evaluate(() => {
    const root = document.documentElement;
    root.style.setProperty('--rail-x', '0px');
    root.style.setProperty('--rail-width', '84px');
    root.style.setProperty('--rail-top', '120px');
    root.style.setProperty('--rail-bottom', '336px');
    root.dataset.railControls = 'full';
  });
  const mirroredPlayer = (await page.getByRole('complementary', { name: 'Mini player' }).boundingBox())!;
  expect(mirroredPlayer.x).toBeGreaterThanOrEqual(0);
  expect(mirroredPlayer.x + mirroredPlayer.width).toBeLessThanOrEqual(84);
  expect(mirroredPlayer.y).toBeGreaterThanOrEqual(120);
  expect(mirroredPlayer.y + mirroredPlayer.height).toBeLessThanOrEqual(336);
});

test('unfolded spread keeps the mini player in the side rail, off the fold', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.setContent(`<html class="native-app side-rail" data-fold-posture="flat" data-fold-axis="vertical" data-fold-active><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><main class="native-shell tab-shelf has-mini-player shelf-landscape">
    <section class="library-pane"></section><section class="player-pane has-native-player"></section>
    <aside class="mini-player" aria-label="Mini player">
      <button class="mini-cover-button" aria-label="Open current book">Book</button>
      <div class="mini-actions"><button class="mini-play" aria-label="Pause">Pause</button></div>
    </aside></main></body></html>`);
  await page.evaluate(() => {
    const root = document.documentElement;
    for (const [name, value] of Object.entries({ '--fold-x': '475px', '--fold-y': '0px', '--fold-width': '1px',
      '--fold-height': '669px', '--rail-x': '867px', '--rail-width': '84px', '--rail-top': '120px', '--rail-bottom': '380px' })) {
      root.style.setProperty(name, value);
    }
  });
  const player = (await page.getByRole('complementary', { name: 'Mini player' }).boundingBox())!;
  expect(player.x).toBeGreaterThanOrEqual(867);
  expect(player.x + player.width).toBeLessThanOrEqual(951);
  expect(player.y).toBeGreaterThanOrEqual(120);
  expect(player.y + player.height).toBeLessThanOrEqual(380);
  await expect(page.locator('.player-pane')).toBeHidden();
  await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible();
});

test('wide Duo gives Shelf both leaves while Listening keeps the player spread', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  const stylesheet = readStylesheet(new URL('../../src/styles.css', import.meta.url));
  await page.setContent(`<html class="native-app side-rail" data-fold-posture="half-open" data-fold-axis="vertical" data-fold-active><head>
    <style>${stylesheet}</style>
    </head><body><main class="native-shell tab-shelf has-mini-player shelf-landscape shelf-folded">
    <section class="library-pane"><div class="shelf-layout-controls">Layout</div><div class="book-list is-grid"><div class="book-leaf">
      ${Array.from({ length: 12 }, (_, index) => `<section class="book-sort-run"><div class="book-run-books"><button class="book-row">Book ${index + 1}</button></div></section>`).join('')}
    </div></div></section><section class="player-pane">Player</section>
    </main></body></html>`);
  await page.evaluate(() => {
    const root = document.documentElement;
    root.className = 'native-app side-rail';
    root.dataset.foldPosture = 'half-open';
    root.dataset.foldAxis = 'vertical';
    root.setAttribute('data-fold-active', '');
    for (const [name, value] of Object.entries({ '--fold-x': '460px', '--fold-width': '31px',
      '--fold-height': '669px', '--status-h': '44px', '--tabs-h': '0px' })) {
      root.style.setProperty(name, value);
    }
  });

  await expect(page.locator('.player-pane')).toBeHidden();
  await expect(page.locator('.shelf-layout-controls')).toBeHidden();
  const libraryPane = (await page.locator('.library-pane').boundingBox())!;
  expect(libraryPane.x).toBeLessThanOrEqual(0.5);
  expect(libraryPane.x + libraryPane.width).toBeGreaterThanOrEqual(950.5);
  // Covers read straight across the spread: six to a row, three on each leaf.
  const covers = await Promise.all((await page.locator('.book-row').all()).map(async book => (await book.boundingBox())!));
  for (const box of covers) expect(box.x + box.width <= 460 || box.x >= 491).toBe(true);
  expect(covers.slice(0, 6).every(box => Math.abs(box.y - covers[0].y) < 1 && Math.abs(box.width - covers[0].width) < 1)).toBe(true);
  expect(covers.slice(0, 6).map(box => box.x)).toEqual([...covers.slice(0, 6).map(box => box.x)].sort((a, b) => a - b));
  expect(covers[2].x + covers[2].width).toBeLessThanOrEqual(460);
  expect(covers[3].x).toBeGreaterThanOrEqual(491);
  expect(covers[6].y).toBeGreaterThan(covers[0].y);

  await page.locator('.book-list').evaluate(list => {
    list.setAttribute('class', 'book-list is-list');
    const run = (index: number) => `<div class="book-sort-run">
        <div class="book-sort-group"><span>Series</span><strong>Series ${index + 1}</strong></div>
        <div class="book-run-books">${Array.from({ length: index === 0 ? 3 : 1 }, (_, bookIndex) =>
          `<button class="book-row">Book ${index + 1}.${bookIndex + 1}</button>`).join('')}</div>
      </div>`;
    list.innerHTML = `<div class="book-leaf">${run(0)}${run(2)}</div><div class="book-leaf">${run(1)}${run(3)}</div>`;
  });
  const leaves = await page.locator('.book-leaf').all();
  const firstRun = (await leaves[0].locator('.book-sort-run').first().boundingBox())!;
  const secondRun = (await leaves[1].locator('.book-sort-run').first().boundingBox())!;
  expect(firstRun.x + firstRun.width).toBeLessThanOrEqual(460);
  expect(secondRun.x).toBeGreaterThanOrEqual(491);
  for (const book of await leaves[0].locator('.book-sort-run').first().locator('.book-row').all()) {
    const box = (await book.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(460);
  }

  // Grouped covers are one flow. Short groups pair up, one to a leaf; a group
  // of loose books wraps six across; a long series runs out to the right.
  await page.locator('.book-list').evaluate(list => {
    list.setAttribute('class', 'book-list is-grid');
    const run = (name: string, count: number, sequence: boolean) => `<section class="book-sort-run ${sequence ? 'is-sequence' : ''}">
        <div class="book-sort-group"><button class="book-sort-group-toggle"><span>Series</span><strong>${name}</strong><em>${count} books</em></button></div>
        <div class="book-run-books">${Array.from({ length: count }, (_, bookIndex) =>
          `<button class="book-row">${name} ${bookIndex + 1}</button>`).join('')}</div>
      </section>`;
    list.innerHTML = `<div class="book-leaf">${run('Pair A', 1, true)}${run('Pair B', 2, true)}${run('Long', 8, true)}${run('Loose', 8, false)}</div>`;
  });
  const offHinge = (box: { x: number; width: number }) => box.x + box.width <= 460 || box.x >= 491;
  const boxes = async (name: string) => Promise.all((await page.locator('.book-row', { hasText: new RegExp(`^${name} `) }).all())
    .map(async book => (await book.boundingBox())!));
  const [pairA, pairB] = [await boxes('Pair A'), await boxes('Pair B')];
  expect(pairA[0].x + pairA[0].width).toBeLessThanOrEqual(460);
  expect(pairB[0].x).toBeGreaterThanOrEqual(491);
  expect(Math.abs(pairA[0].y - pairB[0].y)).toBeLessThan(1);

  const loose = await boxes('Loose');
  expect(loose.every(offHinge)).toBe(true);
  expect(loose[5].y).toBe(loose[0].y);
  expect(loose[6].y).toBeGreaterThan(loose[0].y);

  const strip = page.locator('.book-sort-run', { hasText: 'Long' }).locator('.book-run-books');
  const viewport = (await strip.boundingBox())!;
  const shown = async () => (await boxes('Long')).filter(box => box.x + box.width > viewport.x && box.x < viewport.x + viewport.width);
  let long = await boxes('Long');
  expect(long.every(box => box.y === long[0].y)).toBe(true);
  expect((await shown()).every(offHinge)).toBe(true);
  // Six covers stand whole, three to a leaf, and the edge of the seventh
  // shows past them so the row is seen to go on.
  const edge = viewport.x + viewport.width;
  expect((await shown()).filter(box => box.x + box.width <= edge + 0.5)).toHaveLength(6);
  expect(long[6].x).toBeLessThan(edge - 20);
  expect(long[6].x + long[6].width).toBeGreaterThan(edge + 20);
  // Thrown to its end, the row comes to rest a whole spread on: the last
  // two books lead the left leaf, with none on the hinge.
  await strip.evaluate(row => row.scrollTo({ left: row.scrollWidth, behavior: 'instant' }));
  long = await boxes('Long');
  expect(Math.abs(long[6].x - viewport.x)).toBeLessThan(1);
  expect((await shown()).every(offHinge)).toBe(true);
  expect(await shown()).toHaveLength(2);

  // An open book takes the right leaf, and the Shelf narrows to the left
  // leaf as Listening lays it out, so every cover it shows is whole there.
  const coverPlaces = () => page.locator('.book-row').evaluateAll(rows => rows.map(row => {
    const box = row.getBoundingClientRect();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    return { x, right: box.right, onScreen: x > 0 && x < innerWidth && y > 0 && y < innerHeight,
      shown: row.contains(document.elementFromPoint(x, y)) };
  }));
  await page.locator('main').evaluate(main => main.classList.add('library-book-open'));
  await expect(page.locator('.player-pane')).toBeVisible();
  expect((await page.locator('.player-pane').boundingBox())!.x).toBeGreaterThanOrEqual(460);
  const shelf = (await page.locator('.library-pane').boundingBox())!;
  expect(shelf.x + shelf.width).toBeLessThanOrEqual(491);
  const open = (await coverPlaces()).filter(cover => cover.onScreen && cover.shown);
  expect(open.length).toBeGreaterThan(0);
  expect(open.every(cover => cover.right <= 460)).toBe(true);
  await page.locator('main').evaluate(main => main.classList.remove('library-book-open'));

  await page.locator('main').evaluate(main => {
    main.classList.remove('tab-shelf');
    main.classList.add('tab-reading');
  });
  await expect(page.locator('.player-pane')).toBeVisible();
  const playerPane = (await page.locator('.player-pane').boundingBox())!;
  expect(playerPane.x).toBeGreaterThanOrEqual(475);
  expect(await page.locator('main').evaluate(main => getComputedStyle(main, '::after').display)).toBe('none');
});

test('Duo page headers keep useful controls and drop decorative subtitles', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  const stylesheet = readStylesheet(new URL('../../src/styles.css', import.meta.url));
  await page.setContent(`<html class="native-app" data-fold-posture="half-open" data-fold-axis="vertical" data-fold-active><head>
    <style>${stylesheet}</style>
    </head><body><main class="native-shell tab-shelf">
      <section class="library-pane" style="width:460px">
        <div class="pane-title">
          <div><span class="eyebrow">The Collection</span><h1>OperaLibre</h1></div>
          <div class="pane-actions">
            ${Array.from({ length: 5 }, (_, index) => `<button class="icon-button" aria-label="Action ${index + 1}">${index + 1}</button>`).join('')}
          </div>
        </div>
      </section>
      <section class="games-shell"><header class="games-head"><span class="eyebrow">The Parlour</span><h1>Games</h1><p>Small diversions for long listens.</p></header></section>
      <section class="settings-shell"><header class="settings-head"><div class="settings-heading"><span class="eyebrow">The Study</span><h1>Settings</h1></div></header></section>
    </main></body></html>`);

  await expect(page.getByText('The Collection')).toBeHidden();
  await expect(page.getByText('The Parlour')).toBeHidden();
  await expect(page.getByText('Small diversions for long listens.')).toBeHidden();
  await expect(page.getByText('The Study')).toBeHidden();
  expect(await page.getByText('The Collection').evaluate(element => getComputedStyle(element).display)).toBe('none');
  expect(await page.getByText('The Parlour').evaluate(element => getComputedStyle(element).display)).toBe('none');
  expect(await page.getByText('Small diversions for long listens.').evaluate(element => getComputedStyle(element).display)).toBe('none');
  expect(await page.getByText('The Study').evaluate(element => getComputedStyle(element).display)).toBe('none');

  const wordmark = (await page.getByRole('heading', { name: 'OperaLibre' }).boundingBox())!;
  const actions = (await page.locator('.pane-actions').boundingBox())!;
  expect(Math.abs(wordmark.y + wordmark.height / 2 - (actions.y + actions.height / 2))).toBeLessThanOrEqual(2);
  expect(actions.x + actions.width).toBeLessThanOrEqual(460);
});

test('Get Books keeps controls on the left leaf and books on the right leaf', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.setContent(`<html class="native-app side-rail" data-fold-posture="flat" data-fold-axis="vertical"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><main class="native-shell tab-shelf shelf-split shelf-landscape device-ipad has-mini-player">
      <aside class="library-pane purchase-browsing">
        <header class="pane-title"><h1>OperaLibre</h1></header>
        <div class="library-toolbar">
          <div class="source-toggle shelf-navigation"><button>Library</button><button>Get books</button></div>
          <div class="purchase-source"><div class="purchase-tabs"><button>All accounts</button><button>Libro.fm</button><button>Audible</button></div></div>
          <div class="library-search-row">Search</div><div class="library-controls"><label class="library-sort">Sort</label><button class="library-sort-direction">Down</button><div class="view-toggle"><button>List</button><button>Compact</button><button>Grid</button></div></div>
        </div>
        <div class="purchase-results">
          <div class="purchase-settings-pane"><details class="purchase-console"><summary>Activity</summary><section style="height:900px">Download activity</section></details></div>
          <div class="purchase-books-pane">
            <section class="libro-catalog"><header class="libro-catalog-head"><h2>Libro.fm</h2></header><ol class="libro-purchases purchase-book-list purchase-book-list--list"><li class="purchase-book-row"><span class="libro-purchase-cover"></span><span class="libro-purchase-copy"><h3>Taipei Story</h3><p>Author</p></span><button>Import</button></li></ol></section>
            <section class="libro-catalog"><header class="libro-catalog-head"><h2>Audible</h2></header></section>
            <div class="audible-list purchase-book-list purchase-book-list--list"><div class="audible-row purchase-book-row"><span class="audible-cover"></span><span class="audible-copy"><strong>12 Rules for Life</strong><span>Author</span></span><button>Download</button></div></div>
          </div>
        </div>
      </aside>
      <section class="player-pane has-native-player"></section>
      <aside class="mini-player" aria-label="Mini player"><button class="mini-cover-button">Book</button><div class="mini-actions"><button>Pause</button></div></aside>
    </main></body></html>`);
  await page.evaluate(() => {
    const root = document.documentElement;
    for (const [name, value] of Object.entries({ '--fold-x': '460px', '--fold-width': '31px',
      '--status-h': '44px', '--tabs-h': '0px', '--native-viewport-height': '669px',
      '--rail-x': '895px', '--rail-width': '56px', '--rail-top': '240px', '--rail-bottom': '480px' })) {
      root.style.setProperty(name, value);
    }
  });

  for (const selector of ['.pane-title', '.library-toolbar', '.purchase-settings-pane']) {
    const box = (await page.locator(selector).boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(460);
  }
  for (const selector of ['.library-search-row', '.library-controls']) {
    const box = (await page.locator(selector).boundingBox())!;
    expect(box.width).toBeGreaterThan(350);
  }
  // Both shelf tabs stay with the controls; neither spills across to the books.
  for (const tab of await page.locator('.shelf-navigation button').all()) {
    const box = (await tab.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(460);
  }
  const storeTabs = (await page.locator('.purchase-tabs').boundingBox())!;
  expect(storeTabs.width).toBeGreaterThan(350);
  const books = (await page.locator('.purchase-books-pane').boundingBox())!;
  expect(books.x).toBeGreaterThanOrEqual(491);
  await expect(page.locator('.player-pane')).toBeHidden();
  await expect(page.getByLabel('Mini player')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible();
  const player = (await page.getByLabel('Mini player').boundingBox())!;
  expect(player.x).toBeGreaterThanOrEqual(491);
  await expect(page.locator('.purchase-settings-pane')).toHaveCSS('overflow-y', 'auto');
  await expect(page.locator('.purchase-books-pane')).toHaveCSS('overflow-y', 'auto');
  const libroRow = (await page.locator('.libro-purchases .purchase-book-row').boundingBox())!;
  const audibleRow = (await page.locator('.audible-list .purchase-book-row').boundingBox())!;
  for (const row of await page.locator('.purchase-book-list .purchase-book-row').all()) {
    await expect(row).toHaveCSS('border-top-width', '0px');
  }
  for (const heading of await page.locator('.purchase-books-pane .libro-catalog-head').all()) {
    await expect(heading).toHaveCSS('border-bottom-width', '1px');
  }
  expect(libroRow.width).toBe(audibleRow.width);
  expect((await page.locator('.libro-purchase-cover').boundingBox())!.width)
    .toBe((await page.locator('.audible-cover').boundingBox())!.width);
  expect((await page.locator('.libro-purchases button').boundingBox())!.width)
    .toBe((await page.locator('.audible-list button').boundingBox())!.width);
});

test('Ledger keeps its two leaves when flat; half-open Settings splits into two scrollers', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.setContent(`<html class="native-app" data-fold-axis="vertical" data-fold-active><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body>
    <article class="profile-page ledger-dashboard">
      <div class="ledger-upper"><p style="height:1200px">Upper</p></div>
      <div class="ledger-lower"><p style="height:1200px">Lower</p></div>
    </article>
    <section class="settings-shell">
      <header class="settings-head"><h1>Settings</h1></header>
      <div class="settings-cards">
        <div class="settings-upper"><p style="height:1200px">Upper</p></div>
        <div class="settings-lower"><p style="height:1200px">Lower</p></div>
      </div>
    </section>
    </body></html>`);
  await page.evaluate(() => {
    const root = document.documentElement;
    for (const [name, value] of Object.entries({ '--fold-x': '460px', '--fold-width': '31px',
      '--status-h': '44px', '--tabs-h': '80px' })) {
      root.style.setProperty(name, value);
    }
  });
  const columnCount = () => page.locator('.ledger-dashboard').evaluate(el => getComputedStyle(el).columnCount);
  const overflowY = (selector: string) => page.locator(selector).evaluate(el => getComputedStyle(el).overflowY);

  await page.evaluate(() => {
    document.documentElement.dataset.foldPosture = 'flat';
    document.documentElement.removeAttribute('data-fold-active');
  });
  expect(await columnCount()).toBe('auto');
  expect(await overflowY('.ledger-upper')).toBe('auto');
  expect(await overflowY('.settings-upper')).not.toBe('auto');
  await expect(page.locator('.ledger-dashboard')).toHaveCSS('padding-bottom', '0px');
  await expect(page.locator('.ledger-upper')).toHaveCSS('padding-bottom', '0px');
  await expect(page.locator('.ledger-lower')).toHaveCSS('padding-bottom', '0px');
  const flatLedgerUpper = (await page.locator('.ledger-upper').boundingBox())!;
  const flatLedgerLower = (await page.locator('.ledger-lower').boundingBox())!;
  expect(flatLedgerUpper.x + flatLedgerUpper.width).toBeLessThanOrEqual(460);
  expect(flatLedgerLower.x).toBeGreaterThanOrEqual(491);
  const flatTop = flatLedgerUpper.y;

  await page.evaluate(() => {
    document.documentElement.dataset.foldPosture = 'half-open';
    document.documentElement.setAttribute('data-fold-active', '');
  });
  expect(await columnCount()).toBe('auto');
  for (const selector of ['.ledger-upper', '.ledger-lower', '.settings-upper', '.settings-lower']) {
    expect(await overflowY(selector)).toBe('auto');
  }
  const ledgerUpper = (await page.locator('.ledger-upper').boundingBox())!;
  const ledgerLower = (await page.locator('.ledger-lower').boundingBox())!;
  expect(ledgerUpper.x + ledgerUpper.width).toBeLessThanOrEqual(460);
  expect(ledgerLower.x).toBeGreaterThanOrEqual(491);
  expect(ledgerUpper.y).toBe(flatTop);
  await page.evaluate(() => { document.documentElement.style.setProperty('--status-h', '82px'); });
  expect((await page.locator('.ledger-upper').boundingBox())!.y).toBe(flatTop);
  const settingsUpper = (await page.locator('.settings-upper').boundingBox())!;
  const settingsLower = (await page.locator('.settings-lower').boundingBox())!;
  expect(settingsUpper.x + settingsUpper.width).toBeLessThanOrEqual(460);
  expect(settingsLower.x).toBeGreaterThanOrEqual(491);

  await page.locator('.ledger-upper').evaluate(el => { el.scrollTop = 500; });
  expect(await page.locator('.ledger-lower').evaluate(el => el.scrollTop)).toBe(0);
});

test('Ledger totals keep every value on one baseline when labels wrap', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 500 });
  await page.setContent(`<html class="native-app"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body>
    <article class="profile-page ledger-dashboard">
      <section class="profile-headline">
        <div class="headline-primary"><span class="headline-value">97<span class="headline-unit">h 22m</span></span><span class="headline-label">Listened since May 2026</span></div>
        <dl class="headline-secondary">
          <div><dt>Books finished</dt><dd>17</dd></div>
          <div><dt>Current streak</dt><dd>14<span class="dd-unit">d</span></dd></div>
          <div><dt>Longest streak</dt><dd>14<span class="dd-unit">d</span></dd></div>
          <div><dt>Per active day</dt><dd>115<span class="dd-unit">m</span></dd></div>
        </dl>
      </section>
    </article>
    </body></html>`);

  const tops = await page.locator('.headline-secondary dd').evaluateAll(values => values.map(value => value.getBoundingClientRect().top));
  expect(Math.max(...tops) - Math.min(...tops)).toBeLessThan(1);
});

test('Software versions collapses to the phone layout inside a narrow Duo leaf', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.setContent(`<html class="native-app"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body>
    <section class="admin-card admin-software-card" style="width:520px">
      <div class="admin-software-head">
        <div class="admin-software-copy"><h2>OperaLibre software</h2><p>Review installed versions and manage available updates in one place.</p></div>
        <div class="admin-software-actions"><button>Check for updates</button></div>
      </div>
      <div class="admin-software-versions">
        <article class="update-available"><div class="admin-software-version-head"><div><span>Server</span><strong>Current</strong></div><span class="admin-update-badge">0.4.3 available</span></div></article>
        <article><div class="admin-software-version-head"><div><span>Web frontend</span><strong>Development</strong></div></div></article>
      </div>
    </section>
    </body></html>`);

  const cards = await page.locator('.admin-software-versions > article').evaluateAll(items => items.map(item => {
    const rect = item.getBoundingClientRect();
    return { x: rect.x, y: rect.y, width: rect.width };
  }));
  expect(cards[1].y).toBeGreaterThan(cards[0].y);
  expect(cards[0].width).toBeGreaterThan(470);
  expect((await page.getByText('Server', { exact: true }).boundingBox())!.width).toBeGreaterThan(35);
});

test('half-open reader clears the horizontal hinge and keeps its transport on the lower half', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, {
      posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 30, axis: 'horizontal', active: true }
    });
  });
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const transport = (await page.locator('.epub-audiobar').boundingBox())!;
  expect(stage.y + stage.height).toBeLessThanOrEqual(460);
  expect(transport.y).toBeGreaterThanOrEqual(490);
  expect(transport.y + transport.height).toBeLessThanOrEqual(951);
});

test('closed landscape reader docks listening controls beside the page', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'closed', angle: 0 });
  });

  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const transport = (await page.locator('.epub-audiobar').boundingBox())!;
  const footer = (await page.locator('.epub-bottombar').boundingBox())!;
  expect(transport.x).toBeGreaterThanOrEqual(stage.x + stage.width);
  expect(transport.width).toBeLessThanOrEqual(64);
  expect(transport.height).toBeGreaterThan(300);
  const reclaimedCornerInset = 951 - (transport.x + transport.width);
  expect(reclaimedCornerInset).toBeGreaterThanOrEqual(8);
  expect(reclaimedCornerInset).toBeLessThanOrEqual(12);
  expect(footer.height).toBeLessThan(48);
});

test('the reader remembers a different text size for the closed screen than the open one', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  const size = page.locator('.epub-font-controls span');
  const grow = page.getByRole('button', { name: 'Increase reader text size' });
  const setPosture = (state: DeviceFoldState) => page.evaluate(async state => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, state);
  }, state);

  await page.getByRole('button', { name: /^Appearance/ }).click();
  await expect(size).toHaveText(/100%/);
  await grow.click();
  await expect(size).toHaveText(/110%/);

  await setPosture({ posture: 'closed', angle: 0 });
  await expect(size).toHaveText(/100%/);
  await grow.click();
  await grow.click();
  await expect(size).toHaveText(/120%/);

  await setPosture({ posture: 'flat', angle: 180,
    fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  await expect(size).toHaveText(/110%/);

  await setPosture({ posture: 'closed', angle: 0 });
  await expect(size).toHaveText(/120%/);
});

// Wait for the EPUB to finish laying out before sending taps to the page.
async function readerSettled(page: Page) {
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('.epub-stage')!;
    const frame = stage.querySelector('iframe');
    const rendition = (window as any).__operalibreReader.rendition;
    return !!frame && frame.offsetHeight === stage.clientHeight && !!rendition.currentLocation()?.start?.cfi;
  })).toBe(true);
}

test('a sentence near the left of the reader seeks narration instead of turning back', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await readerSettled(page);
  const paragraph = page.frameLocator('.epub-stage iframe').locator('p').nth(1);
  const box = (await paragraph.boundingBox())!;
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const edge = Math.min(80, stage.width * 0.15);
  const x = box.x + edge + 10;
  expect(x - stage.x).toBeGreaterThan(edge);
  expect(x - stage.x).toBeLessThan(stage.width / 4);
  await page.mouse.click(x, box.y + 10);
  await expect(page.getByLabel('Narration position')).toHaveValue('20');
});

test('a tap in the wrapper padding at the right of the page turns forward instead of seeking hidden text', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
    // Browser fixtures have no iOS safe-area inset. Reproduce the open
    // device's stage-wrapper padding so the catcher is wider than the EPUB.
    const wrap = document.querySelector<HTMLElement>('.epub-stage-wrap')!;
    wrap.style.paddingInline = '84px';
  });
  await readerSettled(page);
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const catcher = (await page.locator('.epub-tapzones').boundingBox())!;
  expect(catcher.x + catcher.width).toBeGreaterThan(stage.x + stage.width);
  const currentCfi = () => page.evaluate(() =>
    (window as any).__operalibreReader.rendition.currentLocation()?.start?.cfi as string | undefined);
  const before = await currentCfi();
  await page.mouse.click(catcher.x + catcher.width - 4, catcher.y + catcher.height / 2);
  await expect.poll(currentCfi).not.toBe(before);
  await expect(page.getByLabel('Narration position')).toHaveValue('0');
  await expect(page.getByText(/Reading freely/)).toBeVisible();
});

test('a fold that turns on the spread and shortens the stage lays the page out at the new height', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  // Listening where the reader opens means no catch-up row arrives to resize
  // the stage before the fold does.
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&listening=1`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  const page0 = () => page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('.epub-stage')!;
    const frame = stage.querySelector('iframe');
    const rendition = (window as any).__operalibreReader.rendition;
    return { href: rendition.currentLocation()?.start?.href as string | undefined,
      laidOut: !!frame && frame.offsetHeight === stage.clientHeight };
  });
  await expect.poll(page0).toEqual({ href: 'c1.xhtml', laidOut: true });
  // The stage loses height in the same render that turns the spread on, as
  // when the transport moves with the hinge, so epub.js measures the new
  // size before the resize observer reports it.
  await page.evaluate(async () => {
    const rendition = (window as any).__operalibreReader.rendition;
    const spread = rendition.spread.bind(rendition);
    rendition.spread = (...args: unknown[]) => {
      document.querySelector<HTMLElement>('.epub-stage-wrap')!.style.paddingBottom = '40px';
      return spread(...args);
    };
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  });
  await expect.poll(() => page.evaluate(() => (window as any).__operalibreReader.rendition.settings.spread)).toBe('always');
  await expect.poll(page0).toEqual({ href: 'c1.xhtml', laidOut: true });
});

test('reader survives folding, rotating, flattening and closing without replacing its book', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  const rendition = await page.evaluateHandle(() => (window as any).__operalibreReader.rendition);
  await expect.poll(() => rendition.evaluate(value => value.currentLocation()?.start?.href)).toContain('c1.xhtml');
  const states: Array<{ width: number; height: number; state: DeviceFoldState; spread: string }> = [
    { width: 951, height: 669, spread: 'always', state: { posture: 'half-open', angle: 90,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } } },
    { width: 669, height: 951, spread: 'none', state: { posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: true } } },
    { width: 951, height: 669, spread: 'always', state: { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } } },
    { width: 951, height: 669, spread: 'always', state: { posture: 'flat', angle: 180,
      fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } } },
    { width: 466, height: 678, spread: 'none', state: { posture: 'closed', angle: 0 } }
  ];
  for (const { width, height, state, spread } of states) {
    await page.setViewportSize({ width, height });
    await page.evaluate(async state => {
      const modulePath = '/src/deviceFold.ts';
      const { applyDeviceFold } = await import(modulePath);
      applyDeviceFold(document.documentElement, state);
    }, state);
    await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe(spread);
    expect(await rendition.evaluate(value => value === (window as any).__operalibreReader.rendition)).toBe(true);
    await expect.poll(() => rendition.evaluate(value => value.currentLocation()?.start?.href), { message: `${state.posture} ${state.fold?.axis}` }).toContain('c1.xhtml');
    await expect(page.locator('.epub-error')).toHaveCount(0);
  }
  await expect(page.locator('html')).not.toHaveAttribute('data-fold-axis');
  await expect(page.locator('html')).not.toHaveAttribute('data-fold-active');
});

test('choosing one page keeps the flat reader single while half open still splits', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('operalibre.reader.flatSpread', '0'));
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  const rendition = await page.evaluateHandle(() => (window as any).__operalibreReader.rendition);
  const fold = (state: DeviceFoldState) => page.evaluate(async state => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, state);
  }, state);
  await fold({ posture: 'flat', angle: 180, fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe('none');
  await fold({ posture: 'half-open', angle: 110, fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe('always');
});

test('fully opening the reader redraws the active follow-along highlight', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.addInitScript(() => localStorage.setItem('operalibre.readerFollow', '1'));
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: true } });
  });
  const drawnHighlights = () => page.evaluate(() =>
    document.querySelectorAll('.readalong-highlight').length
  );
  await expect.poll(drawnHighlights).toBeGreaterThan(0);

  await page.setViewportSize({ width: 951, height: 669 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'flat', angle: 180,
      fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  });

  await expect.poll(drawnHighlights).toBeGreaterThan(0);
  await expect(page.getByRole('button', { name: 'Stop following narration', exact: true })).toBeVisible();
});

test('portrait fold bounds the shelf, settings and administration to independent surfaces', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  const books = library(30);
  books[0].tracks[0].title = 'Part Two: Our Calling: 30. The Betrayal';
  books[0].chapters = [{ id: 'chapter-1', title: books[0].tracks[0].title,
    trackId: books[0].tracks[0].id, trackIndex: 0, startSeconds: 0, endSeconds: 120, source: 'embedded' }];
  books[0].readingFile = { id: 'ebook', fileName: 'fixture.epub', extension: 'epub', contentType: 'application/epub+zip', url: '/fixture.epub' };
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.games.enabled', 'true');
  });
  const user = { id: 'layout-owner', username: 'Layout owner', isAdmin: true, isOwner: true,
    canApproveLibationRequests: true, allowedBookIds: null, libationAccess: 'none',
    shareProgress: false, announceFinishes: false, notifyFinishes: false, createdAt: '1700000000' };
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = books;
    else if (path === '/api/users') body = [user];
    else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
    else if (path === '/api/libation/setup') body = { canSignIn: false, busy: false, checks: [] };
    else if (path === '/api/me/libro') body = { connected: false, email: null, syncedAt: null, accounts: [], books: [], jobs: [] };
    else if (path === '/api/update') body = { currentVersion: '0.4.2', updateAvailable: false };
    else if (path === '/api/profile/stats') body = { totalHoursRead: 12, booksFinished: 2, totalTracksCompleted: 4,
      currentStreakDays: 1, longestStreakDays: 2, avgDailyMinutes: 20, lastListenedAt: null,
      favoriteNarrator: null, favoriteGenre: null, daysActive: 2, memberSince: '1700000000',
      streakCalendar: [], recentBooks: [], measuringSince: null };
    await route.fulfill({ json: body });
  });
  await page.goto(`${site.url}test/duo-shell.html`);
  await expect(page.locator('.book-row')).toHaveCount(30);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: false } });
  });
  const checkPanes = async (upper: string, lower: string) => {
    const top = (await page.locator(upper).boundingBox())!;
    const bottom = (await page.locator(lower).boundingBox())!;
    expect(top.y).toBeGreaterThanOrEqual(0);
    expect(top.y + top.height).toBeLessThanOrEqual(460.5);
    expect(bottom.y).toBeGreaterThanOrEqual(490.5);
    expect(bottom.y + bottom.height).toBeLessThanOrEqual(951.5);
    for (const selector of [upper, lower]) {
      expect(await page.locator(selector).evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    }
  };
  // Just browsing, the library keeps the whole screen and the transport is
  // the floating mini-player — no player page forced onto the lower screen.
  const browsingLibrary = (await page.locator('.library-pane').boundingBox())!;
  expect(browsingLibrary.y).toBeLessThanOrEqual(0.5);
  expect(browsingLibrary.y + browsingLibrary.height).toBeGreaterThan(460.5);
  await expect(page.locator('.player-pane')).toBeHidden();

  await page.locator('.book-row').first().click();
  await checkPanes('.library-pane', '.player-pane');
  await expect(page.locator('.book-quick-play')).toBeVisible();
  const quickPlay = (await page.locator('.book-quick-play').boundingBox())!;
  const detailPane = (await page.locator('.player-pane').boundingBox())!;
  expect(quickPlay.y + quickPlay.height).toBeLessThanOrEqual(detailPane.y + detailPane.height);
  const readAlong = page.getByRole('button', { name: `Open read along for ${books[0].title}`, exact: true });
  await expect(readAlong).toBeVisible();
  const readAlongBounds = (await readAlong.boundingBox())!;
  const bookPaneBounds = (await page.locator('.player-pane').boundingBox())!;
  expect(readAlongBounds.x).toBeGreaterThanOrEqual(bookPaneBounds.x);
  expect(readAlongBounds.x + readAlongBounds.width).toBeLessThanOrEqual(bookPaneBounds.x + bookPaneBounds.width);
  await page.screenshot({ path: '../../output/duo-shelf-portrait.png' });
  await page.getByRole('button', { name: `Play ${books[0].title}`, exact: true }).click();
  await expect(page.locator('.native-now-playing')).toBeVisible();
  for (const [width, height, axis] of [[951, 669, 'vertical'], [850, 600, 'vertical'], [669, 951, 'horizontal'], [466, 678, 'closed'], [844, 390, 'closed']] as const) {
    await page.setViewportSize({ width, height });
    await page.evaluate(async ({ width, height, axis }) => {
      const modulePath = '/src/deviceFold.ts';
      const { applyDeviceFold } = await import(modulePath);
      applyDeviceFold(document.documentElement, axis === 'closed' ? { posture: 'closed', angle: 0 } : {
        posture: 'half-open', angle: 110,
        fold: axis === 'vertical'
          ? { x: (width - 31) / 2, y: 0, width: 31, height, axis, active: true }
          : { x: 0, y: 460, width, height: 31, axis, active: true }
      });
      document.documentElement.style.setProperty('--tabs-h', axis === 'vertical' ? '0px' : '80px');
    }, { width, height, axis });
    for (const tab of axis === 'closed' ? ['Listening'] : ['Listening', 'Shelf']) {
      // The fixture has HTML tabs instead of UIKit's side rail; zero bottom
      // inset intentionally hides them in landscape. Exercise their handlers.
      await page.locator('.spine-tab').filter({ hasText: tab }).dispatchEvent('click');
      // Shelf is a collection destination in either fold direction. Browsing
      // keeps the library full screen and the transport in the mini player;
      // Listening is the tab that owns the persistent player page.
      if (tab === 'Shelf' && axis !== 'closed') {
        await expect(page.locator('.player-pane')).toBeHidden();
        const library = (await page.locator('.library-pane').boundingBox())!;
        if (axis === 'horizontal') {
          await expect(page.locator('.mini-player')).toBeVisible();
          expect(library.height).toBeGreaterThan(height / 2);
        } else {
          expect(library.width).toBeGreaterThan(width - 2);
          for (const book of await page.locator('.book-row:visible').all()) {
            const box = (await book.boundingBox())!;
            const foldStart = (width - 31) / 2;
            expect(box.x + box.width <= foldStart || box.x >= foldStart + 31).toBe(true);
          }
        }
        await page.screenshot({ path: `../../output/playwright/duo-static-${width}-${tab}.png` });
        continue;
      }
      const pane = page.locator('.player-pane');
      await expect.poll(() => pane.evaluate(el => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
      expect(await pane.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      const bounds = (await pane.boundingBox())!;
      for (const element of await page.locator('.native-now-playing button, .native-now-artwork, .native-now-copy, .native-now-timeline').all()) {
        const box = (await element.boundingBox())!;
        expect(box.y, `${axis} ${width} top`).toBeGreaterThanOrEqual(bounds.y);
        expect(box.y + box.height, `${axis} ${width} bottom`).toBeLessThanOrEqual(bounds.y + bounds.height - (axis === 'vertical' ? 0 : 80) + 1);
      }
      await expect(page.locator('.player-pane > .folio')).toBeHidden();
      await page.screenshot({ path: `../../output/playwright/duo-static-${width}-${tab}.png` });
    }
  }
  await page.setViewportSize({ width: 669, height: 951 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: false } });
  });
  await page.getByRole('button', { name: 'Games', exact: true }).click();
  await checkPanes('.games-shell', '.match-board-frame');
  const gameSummary = (await page.locator('.games-switcher').boundingBox())!;
  const gamePlayer = (await page.locator('.mini-player').boundingBox())!;
  const gameBoard = (await page.locator('.match-board').boundingBox())!;
  expect(gameSummary.x + gameSummary.width).toBeLessThanOrEqual(334.5);
  expect(parseFloat(await page.locator('.games-shell').evaluate(el => getComputedStyle(el).borderRadius))).toBeGreaterThanOrEqual(20);
  await expect(page.locator('.ios-status-veil')).toBeHidden();
  expect(gamePlayer.x).toBeGreaterThanOrEqual(334.5);
  expect(gamePlayer.y + gamePlayer.height).toBeLessThanOrEqual(460.5);
  expect(gameBoard.y).toBeGreaterThanOrEqual(490.5);
  expect(gameBoard.width).toBeGreaterThan(320);
  expect(await page.locator('.match-piece').first().evaluate(el => getComputedStyle(el).fontSize)).toBe('16px');
  await page.screenshot({ path: '../../output/duo-games-portrait.png' });
  // The other games share Chapter Match's frame, so they play on the lower screen too.
  for (const [game, piece] of [['Shelf Sort', '.shelf-stack'], ['Cover Grid', '.slide-tile']] as const) {
    await page.getByRole('tab', { name: game, exact: true }).click();
    await checkPanes('.games-shell', '.match-board-frame');
    const board = (await page.locator('.match-board').boundingBox())!;
    expect(board.y).toBeGreaterThanOrEqual(490.5);
    expect(board.width).toBeGreaterThan(320);
    expect((await page.locator(piece).first().boundingBox())!.width).toBeGreaterThanOrEqual(60);
  }
  await page.getByRole('button', { name: 'Ledger', exact: true }).click();
  await expect(page.locator('.ledger-upper')).toBeVisible();
  await checkPanes('.ledger-upper', '.ledger-lower');
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await checkPanes('.settings-upper', '.settings-lower');
  await page.screenshot({ path: '../../output/duo-settings-portrait.png' });
  await page.getByRole('button', { name: 'Administration', exact: true }).click();
  await checkPanes('.admin-navigation', '.admin-content');
  await page.getByRole('button', { name: 'Users & access', exact: true }).click();
  await checkPanes('.admin-navigation', '.admin-content');
  await page.screenshot({ path: '../../output/duo-admin-portrait.png' });
  await page.setViewportSize({ width: 951, height: 669 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 90,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  });
  await page.waitForFunction(() => !document.documentElement.dataset.foldTransition);
  const left = (await page.locator('.admin-navigation').boundingBox())!;
  const right = (await page.locator('.admin-content').boundingBox())!;
  expect(left.x + left.width).toBeLessThanOrEqual(460);
  expect(right.x).toBeGreaterThanOrEqual(491);
  expect(right.x).toBeLessThanOrEqual(492);
  expect(right.width).toBeGreaterThan(450);
  expect(await page.locator('.admin-content').evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: '../../output/duo-admin-landscape.png' });
  await page.getByRole('button', { name: 'Shelf', exact: true }).click();
  await page.locator('.book-row').first().click();
  await expect(readAlong).toBeVisible();
  const landscapeReadAlong = (await readAlong.boundingBox())!;
  const landscapeBookPane = (await page.locator('.player-pane').boundingBox())!;
  expect(landscapeReadAlong.x).toBeGreaterThanOrEqual(landscapeBookPane.x);
  expect(landscapeReadAlong.x + landscapeReadAlong.width).toBeLessThanOrEqual(landscapeBookPane.x + landscapeBookPane.width);
  await expect(page.getByRole('button', { name: 'Back to Library', exact: true })).toBeVisible();
  await page.screenshot({ path: '../../output/duo-shelf-landscape.png' });
  await page.getByRole('button', { name: 'Back to Library', exact: true }).click();
  await expect(page.locator('.player-pane')).toBeHidden();
  expect((await page.locator('.library-pane').boundingBox())!.width).toBeGreaterThan(900);
  await page.getByRole('button', { name: 'Games', exact: true }).click();
  expect(await page.locator('.match-piece').first().evaluate(el => getComputedStyle(el).fontSize)).toBe('16px');
});

test('a long Now playing title is cut short instead of stretching the listening button', async ({ page }) => {
  await page.setViewportSize({ width: 466, height: 678 });
  await page.setContent(`<html class="native-app platform-ios"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><div id="column" style="width: 362px">
      <div class="book-quick-start">
        <button class="book-quick-play"><span>Play</span><span>Begin this reading</span></button>
        <button class="book-quick-return book-quick-now-playing"><span>Now playing <em>A Title That Runs On Far Past The Width Of Any Cover Screen Column: Audio Collection</em></span></button>
      </div>
    </div></body></html>`);
  const right = async (selector: string) => {
    const box = (await page.locator(selector).boundingBox())!;
    return box.x + box.width;
  };
  const edge = await right('#column');
  expect(await right('.book-quick-play')).toBeLessThanOrEqual(edge + 0.5);
  expect(await right('.book-quick-now-playing')).toBeLessThanOrEqual(edge + 0.5);
});

test('the upright Duo keeps the mini player one width on Shelf and Games', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.setContent(`<html class="native-app platform-ios"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><main class="native-shell tab-shelf has-mini-player">
    <aside class="mini-player" aria-label="Mini player"><button class="mini-meta">Book title</button></aside>
    </main></body></html>`);
  const bounds = async () => {
    const box = (await page.locator('.mini-player').boundingBox())!;
    return { x: box.x, width: box.width };
  };
  const shelf = await bounds();
  await page.locator('main').evaluate(main => main.classList.replace('tab-shelf', 'tab-games'));
  expect(await bounds()).toEqual(shelf);
});

test('a cover-screen player sheet takes the whole width and stops below the clock', async ({ page }) => {
  await page.setViewportSize({ width: 466, height: 678 });
  await page.setContent(`<html class="native-app platform-ios side-rail" data-fold-posture="closed"
    style="--rail-x: 382px; --rail-width: 84px; --rail-top: 170px; --rail-bottom: 392px"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><div class="sleep-sheet-layer">
      <section class="sleep-sheet" role="dialog" style="animation: none"><div style="height: 900px"></div></section>
    </div></body></html>`);
  const sheet = (await page.locator('.sleep-sheet').boundingBox())!;
  // The rail has faded out, so its column is the sheet's to use.
  expect(sheet.x).toBe(0);
  expect(sheet.x + sheet.width).toBe(466);
  // It sits on the bottom edge like a phone's sheet, not as a card above it.
  expect(sheet.y + sheet.height).toBe(678);
  // The clock has not: the sheet's top edge, and its close button, stay under it.
  expect(sheet.y).toBeGreaterThanOrEqual(170 - 8);
  // With the rail on the leading edge no clock sits over the sheet's corner.
  await page.locator('html').evaluate(root => root.style.setProperty('--rail-x', '0px'));
  expect((await page.locator('.sleep-sheet').boundingBox())!.y).toBe(12);
});

test('cover-screen reader without audiobar aligns beside the camera upright and clears safe-area edges sideways', async ({ page }) => {
  await page.setViewportSize({ width: 466, height: 678 });
  await page.setContent(`<html class="native-app platform-ios side-rail" data-fold-posture="closed"
    style="--rail-x: 382px; --rail-width: 84px; --rail-top: 82px; --rail-bottom: 656px"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><div class="epub-reader theme-night fullscreen immersive">
      <header class="epub-topbar">
        <button class="epub-icon-button">X</button>
        <div class="epub-topbar-title"><strong>Taipei Story</strong><span>Author's Note</span></div>
        <div class="epub-topbar-actions"><button class="epub-icon-button">C</button><button class="epub-icon-button">AA</button></div>
      </header>
      <div class="epub-stage-wrap"><div class="epub-stage"></div></div>
      <footer class="epub-bottombar"><button class="epub-audiobar-listen">Listen while you read</button></footer>
    </div></body></html>`);

  const topbar = (await page.locator('.epub-topbar').boundingBox())!;
  const stageWrap = (await page.locator('.epub-stage-wrap').boundingBox())!;
  const close = (await page.locator('.epub-topbar > .epub-icon-button').boundingBox())!;
  expect(topbar.height).toBeCloseTo(82, 0);
  // The close button sits beside the camera cutout (center ~48pt) rather than below a hidden clock.
  expect(close.y + close.height / 2).toBeGreaterThanOrEqual(44);
  expect(close.y + close.height / 2).toBeLessThanOrEqual(52);
  // Stage runs full width right below the topbar.
  expect(stageWrap.x).toBe(0);
  expect(stageWrap.width).toBe(466);
  expect(stageWrap.y).toBeCloseTo(82, 0);

  // Turned sideways on the cover screen, the topbar and stage respect the camera's safe-area edge.
  await page.setViewportSize({ width: 678, height: 466 });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: 66, right: 0, top: 0, bottom: 20 } });
  await page.locator('html').evaluate(root => root.classList.remove('side-rail'));
  const sideClose = (await page.locator('.epub-topbar > .epub-icon-button').boundingBox())!;
  const sideStage = (await page.locator('.epub-stage').boundingBox())!;
  expect(sideClose.x).toBeGreaterThanOrEqual(66);
  expect(sideStage.x).toBeGreaterThanOrEqual(66);
  await cdp.detach();
});

test('open upright Duo reader lifts its header beside the clock and clears the status cluster', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: 0, right: 0, top: 82, bottom: 34 } });
  await page.setContent(`<html class="native-app platform-ios" data-fold-posture="flat" data-fold-axis="horizontal"
    style="--fold-y: 455.5px; --fold-height: 40px"><head>
    <link rel="stylesheet" href="${site.url}src/styles.css?direct">
    </head><body><div class="epub-reader theme-paper fullscreen immersive">
      <header class="epub-topbar">
        <button class="epub-icon-button">X</button>
        <div class="epub-topbar-title"><strong>Alice's Adventures in Wonderland</strong><span>Down the Rabbit-Hole</span></div>
        <div class="epub-topbar-actions"><button class="epub-icon-button">F</button><button class="epub-icon-button">C</button><button class="epub-icon-button">AA</button></div>
      </header>
      <div class="epub-stage-wrap"><div class="epub-stage"></div></div>
      <footer class="epub-bottombar"><div class="epub-audiobar"></div></footer>
    </div></body></html>`);

  const close = (await page.locator('.epub-topbar > .epub-icon-button').boundingBox())!;
  const actions = (await page.locator('.epub-topbar-actions').boundingBox())!;
  const stageWrap = (await page.locator('.epub-stage-wrap').boundingBox())!;
  // The clock and Wi-Fi mark are centered about 48pt down, from x ~550 to the edge.
  expect(close.y + close.height / 2).toBeGreaterThanOrEqual(44);
  expect(close.y + close.height / 2).toBeLessThanOrEqual(52);
  expect(actions.x + actions.width).toBeLessThanOrEqual(669 - 144);
  expect(stageWrap.y).toBeLessThanOrEqual(82);
  await cdp.detach();
});
