import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** How far beyond the pane, in pixels, books are drawn. */
const NEARBY = 1200;

/**
 * Only the first page and pages near the viewport need their book buttons.
 * Until a page is visited, estimate its height from the first page at the
 * current width and text size. A page we leave keeps its actual height, as a
 * multiple of that estimate, so it follows when covers grow or shrink.
 */
export function ShelfPage({ start, count, render }: {
  start: number;
  count: number;
  render: () => ReactNode;
}) {
  const page = useRef<HTMLDivElement>(null);
  const [nearby, setNearby] = useState(false);
  const [focused, setFocused] = useState(false);
  const [heightInBooks, setHeightInBooks] = useState(count);
  const enterFrom = useRef<"start" | "end" | null>(null);
  const visible = start === 0 || nearby || focused;

  useLayoutEffect(() => {
    const element = page.current!;
    const list = element.parentElement!;
    const setBookHeight = (height: number) => list.style.setProperty("--shelf-page-row", `${height}px`);
    if (start === 0) {
      let frame = 0;
      // Measuring lays out the whole shelf. With the last view's estimate it
      // could be too short to hold the reader's scroll position, so the other
      // pages stand tall until the real height is known.
      setBookHeight(1000);
      setBookHeight(element.getBoundingClientRect().height / count || 100);
      const size = new ResizeObserver(([entry]) => {
        const height = entry.contentRect.height;
        if (!height) return;
        // Updating the estimates resizes the observed list. Do it outside
        // the current resize delivery so WebKit can report the new height.
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => {
          setBookHeight(height / count);
        });
      });
      size.observe(element);
      return () => {
        size.disconnect();
        cancelAnimationFrame(frame);
      };
    }
    const pane = element.closest(".library-pane");
    // The observer answers a frame late. A page that opens in view, because
    // the view changed partway down the shelf, draws its books at once.
    const view = pane?.getBoundingClientRect();
    const place = element.getBoundingClientRect();
    if (view && place.height > 0 && place.bottom > view.top - NEARBY && place.top < view.bottom + NEARBY) setNearby(true);
    const observer = new IntersectionObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (!entry.isIntersecting && entry.boundingClientRect.height > 0 && element.querySelector(".book-row")) {
        const first = list.firstElementChild!;
        const bookHeight = first.getBoundingClientRect().height / first.querySelectorAll(".book-row").length;
        setHeightInBooks(entry.boundingClientRect.height / bookHeight);
      }
      setNearby(entry.isIntersecting);
    }, { root: pane, rootMargin: `${NEARBY}px 0px` });
    observer.observe(element);
    return () => observer.disconnect();
  }, [start, count]);

  // Tabbing into an unmounted page should reach its first or last book,
  // including when the user starts from a control below the shelf.
  useLayoutEffect(() => {
    if (!visible || !enterFrom.current) return;
    const rows = page.current!.querySelectorAll<HTMLButtonElement>(".book-row");
    rows[enterFrom.current === "start" ? 0 : rows.length - 1]?.focus();
    enterFrom.current = null;
  }, [visible]);

  return (
    <div className="shelf-page" ref={page}
      style={visible ? undefined : { height: `calc(${heightInBooks} * var(--shelf-page-row, 100px))` }}
      onFocus={(event) => {
        if (!visible) {
          const from = event.relatedTarget;
          enterFrom.current = from instanceof Node && (event.currentTarget.compareDocumentPosition(from) & Node.DOCUMENT_POSITION_FOLLOWING)
            ? "end" : "start";
        }
        setFocused(true);
      }}
      onBlur={(event) => {
        if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setFocused(false);
      }}
    >
      {visible ? render() : (
        <button type="button" className="shelf-page-entry" onClick={() => {
          enterFrom.current = "start";
          setFocused(true);
        }}>Show books {start + 1} to {start + count}</button>
      )}
    </div>
  );
}
