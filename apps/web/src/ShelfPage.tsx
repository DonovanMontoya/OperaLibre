import { useImperativeHandle, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type Ref } from "react";

/** What the keyboard can land on in a page: a book on the shelf, or a purchase's title and action. */
const STOPS = ".book-row, .purchase-book-row button:not(:disabled)";

export const canPageLists = typeof IntersectionObserver !== "undefined" && typeof ResizeObserver !== "undefined";

/** Keeps the end of a long list in reach while its pages change height. */
export function useListEnd(long: boolean, rowCount: number) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!long) return;
    const element = ref.current!;
    const pane = element.closest<HTMLElement>(".library-pane");
    if (!pane) return;
    // Pages can grow as rows load or their padding animates after a view
    // change. Follow the bottom only while the reader is still there.
    let end = 0;
    const size = new ResizeObserver(() => {
      const next = pane.scrollHeight - pane.clientHeight;
      if (next > end && end > 0 && pane.scrollTop >= end - 1) pane.scrollTop = next;
      end = next;
    });
    size.observe(element);
    size.observe(pane);
    return () => size.disconnect();
  }, [long, rowCount]);
  const onKeyDown = long ? (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "End" || event.defaultPrevented || event.shiftKey || event.altKey || event.metaKey || event.ctrlKey) return;
    const pane = event.currentTarget.closest<HTMLElement>(".library-pane");
    if (!pane) return;
    // An animated jump can outlive its target as row heights change.
    event.preventDefault();
    pane.scrollTop = pane.scrollHeight;
  } : undefined;
  return { ref, onKeyDown };
}

/**
 * Only the first page and pages near the viewport need their book buttons.
 * Keep the actual height of each page we leave. Until a page is visited,
 * estimate its height from the first page at the current text size.
 */
export function ShelfPage({ start, count, render, placed, ref }: {
  start: number;
  count: number;
  render: () => ReactNode;
  /** Set by the cover grid, which works out what is near and how tall a page is. */
  placed?: { near: boolean; height: number };
  ref?: Ref<HTMLDivElement>;
}) {
  const page = useRef<HTMLDivElement>(null);
  const [nearby, setNearby] = useState(false);
  const [focused, setFocused] = useState(false);
  const [height, setHeight] = useState<number>();
  const enterFrom = useRef<"start" | "end" | null>(null);
  const visible = start === 0 || (placed ? placed.near : nearby) || focused;
  const observes = !placed;
  useImperativeHandle(ref, () => page.current!, []);

  useLayoutEffect(() => {
    if (!observes) return;
    const element = page.current!;
    if (start === 0) {
      let frame = 0;
      const size = new ResizeObserver(([entry]) => {
        const height = entry.contentRect.height;
        if (!height) return;
        // Updating the estimates resizes the observed list. Do it outside
        // the current resize delivery so WebKit can report the new height.
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => {
          element.parentElement?.style.setProperty("--shelf-page-row", `${height / count}px`);
        });
      });
      size.observe(element);
      return () => {
        size.disconnect();
        cancelAnimationFrame(frame);
      };
    }
    const observer = new IntersectionObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (!entry.isIntersecting && entry.boundingClientRect.height > 0 && element.querySelector(STOPS)) {
        setHeight(entry.boundingClientRect.height);
      }
      setNearby(entry.isIntersecting);
    }, { root: element.closest(".library-pane"), rootMargin: "1200px 0px" });
    observer.observe(element);
    return () => observer.disconnect();
  }, [observes, start, count]);

  // Tabbing into an unmounted page should reach its first or last book,
  // including when the user starts from a control below the shelf.
  useLayoutEffect(() => {
    if (!visible || !enterFrom.current) return;
    const rows = page.current!.querySelectorAll<HTMLButtonElement>(STOPS);
    rows[enterFrom.current === "start" ? 0 : rows.length - 1]?.focus();
    enterFrom.current = null;
  }, [visible]);

  return (
    <div className="shelf-page" ref={page}
      style={visible ? undefined : { height: placed?.height ?? height ?? `calc(${count} * var(--shelf-page-row, 100px))` }}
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
