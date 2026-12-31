type Run = { label: string | null; items: Array<{ book: { id: string } }> };

/**
 * React keys for the shelf's sections, so that a section stays in the page,
 * with the focus one of its books may have, while the shelf changes around it.
 * A section keeps its key while its heading and first book are the same, and
 * otherwise while its heading and any of its books are. The first rule goes
 * first for every section: a heading can come up more than once, and one of
 * its sections must not take the key of another that has not changed.
 */
export function nextRunKeys<R extends Run>(before: ReadonlyMap<R, string>, runs: readonly R[]): Map<R, string> {
  const homes = new Map<string, R>();
  for (const run of before.keys()) {
    if (run.label !== null) for (const { book } of run.items) homes.set(book.id, run);
  }
  const keys = new Map<R, string>();
  const taken = new Set<string>();
  const keep = (run: R, home: R | undefined) => {
    const key = home?.label === run.label && before.get(home);
    if (!key || taken.has(key)) return false;
    keys.set(run, key);
    taken.add(key);
    return true;
  };
  for (const run of runs) {
    const first = run.items[0].book.id;
    // A book with no heading is a section of its own.
    if (run.label === null) keys.set(run, `book-${first}`);
    else if (homes.get(first)?.items[0].book.id === first) keep(run, homes.get(first));
  }
  const used = new Set(before.values());
  // Each heading's next number to try, so that many sections under one heading
  // do not each go through the numbers the others have.
  const untried = new Map<string | null, number>();
  for (const run of runs) {
    if (keys.has(run) || run.items.some(({ book }) => keep(run, homes.get(book.id)))) continue;
    let nth = untried.get(run.label) ?? 0;
    while (used.has(`${nth}-${run.label}`)) nth += 1;
    untried.set(run.label, nth + 1);
    keys.set(run, `${nth}-${run.label}`);
  }
  return keys;
}
