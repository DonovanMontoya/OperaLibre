import { useImperativeHandle, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from "react";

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
      if (!entry.isIntersecting && entry.boundingClientRect.height > 0 && element.querySelector(".book-row")) {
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
    const rows = page.current!.querySelectorAll<HTMLButtonElement>(".book-row");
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
