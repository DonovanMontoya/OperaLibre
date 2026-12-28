import { memo, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { flushSync } from "react-dom";
import { ShelfPage } from "./ShelfPage";
import { coversPerPage } from "./shelfStaging";

/** How far beyond the pane, in pixels, covers are drawn. */
const NEARBY = 1200;

type View = {
  columns: number;
  /** From the top of one row to the top of the next. */
  pitch: number;
  gap: number;
  /** The pages drawn, by position. */
  first: number;
  last: number;
};

const CoverPage = memo(function CoverPage<Run>({ runs, start, count, near, height, render, page }: {
  runs: Run[];
  start: number;
  count: number;
  near: boolean;
  height: number;
  render: (run: Run) => ReactNode;
  page?: Ref<HTMLDivElement>;
}) {
  return <ShelfPage ref={page} start={start} count={count} placed={{ near, height }}
    render={() => runs.slice(start, start + count).map(render)} />;
}) as <Run>(props: { runs: Run[]; start: number; count: number; near: boolean; height: number; render: (run: Run) => ReactNode; page?: Ref<HTMLDivElement> }) => ReactNode;

/**
 * A long shelf of covers, one book to a run, drawing only the pages near the
 * reader. Every row of covers is as tall as the next, so where a page lies
 * follows from the rows above it, whether or not it has been drawn.
 *
 * The leaf around the pages belongs to the shelf. It outlives a change of view,
 * and with it the height of a list row that `ShelfPage` keeps there.
 */
export function CoverPages<Run>({ runs, render }: { runs: Run[]; render: (run: Run) => ReactNode }) {
  const firstPage = useRef<HTMLDivElement>(null);
  // Until a row has been measured the undrawn pages stand far too tall. Too
  // short, and the browser would pull a reader partway down back up the shelf.
  const [view, setView] = useState<View>({ columns: 1, pitch: 1000, gap: 0, first: 0, last: 0 });
  const total = runs.length;

  useLayoutEffect(() => {
    const element = firstPage.current!.parentElement!;
    const list = element.parentElement!;
    const pane = element.closest<HTMLElement>(".library-pane");
    if (!pane) {
      setView(previous => ({ ...previous, last: Infinity }));
      return;
    }
    let shown: View | null = null;
    // A book at the top of the pane and how far down it sits, to put back
    // when a resize or a new text size moves the rows.
    let place: { index: number; offset: number } | null = null;
    const offsetOf = (book: Element) => book.getBoundingClientRect().top - pane.getBoundingClientRect().top;
    const drawn = (index: number, size: number) =>
      element.children[Math.floor(index / size)]?.querySelectorAll(".book-row")[index % size];

    const settle = (commit: (update: () => void) => void) => {
      const page = element.firstElementChild!;
      const { height } = page.getBoundingClientRect();
      if (!height) return;
      const style = getComputedStyle(list);
      const columns = style.gridTemplateColumns.split(" ").length;
      const gap = parseFloat(style.rowGap) || 0;
      const pitch = (height + gap) / Math.ceil(page.childElementCount / columns);
      const top = offsetOf(page);
      const moved = !!shown && (shown.columns !== columns || Math.abs(shown.pitch - pitch) > 0.01);
      const held = moved ? place : null;
      const start = held ? held.offset - Math.floor(held.index / columns) * pitch : top;
      const size = coversPerPage(columns);
      const pageHeight = size / columns * pitch;
      const end = Math.ceil(total / size) - 1;
      const pageAt = (y: number) => Math.min(end, Math.max(0, Math.floor((y - start) / pageHeight)));
      const next = { columns, pitch, gap, first: pageAt(-NEARBY), last: pageAt(pane.clientHeight + NEARBY) };
      if (!shown || moved || shown.first !== next.first || shown.last !== next.last) {
        shown = next;
        commit(() => setView(next));
        const book = held && drawn(held.index, size);
        if (held && book) pane.scrollTop += offsetOf(book) - held.offset;
      }
      const index = Math.floor(-offsetOf(page) / pitch) * columns;
      const book = index < 0 ? null : drawn(index, size);
      place = book ? { index, offset: offsetOf(book) } : null;
    };

    settle(update => update());
    // A scroll or a resize is answered before the browser paints it, so a jump
    // to a distant page never shows an empty shelf.
    const now = () => settle(flushSync);
    pane.addEventListener("scroll", now, { passive: true });
    window.addEventListener("resize", now);
    // Text size, or the pane alone, can change too. Drawing resizes the shelf,
    // so it waits until the sizes at hand have been delivered.
    let frame = 0;
    const size = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(now);
    });
    size.observe(pane);
    size.observe(element.firstElementChild!);
    return () => {
      pane.removeEventListener("scroll", now);
      window.removeEventListener("resize", now);
      size.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [total]);

  const size = coversPerPage(view.columns);
  return Array.from({ length: Math.ceil(total / size) }, (_, index) => {
    const start = index * size;
    const count = Math.min(size, total - start);
    return <CoverPage key={start} runs={runs} start={start} count={count} render={render}
      page={index === 0 ? firstPage : undefined}
      near={index >= view.first && index <= view.last}
      height={Math.ceil(count / view.columns) * view.pitch - view.gap} />;
  });
}
