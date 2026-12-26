// Holding a planned book and dragging it to another place in Up Next. The finger moves the rows by themselves; the app only
// hears where the book was let go, and puts the list in order. Only pages that can be touched load this.
// A hold this long lifts a book, unless the finger moved further than that first: then it scrolls.
const HOLD = 350, SLOP = 8, EDGE = 64, STEP = 14, SETTLE = 180;
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches, by = (l, id) => [...l].find(t => t.identifier === id);
const scroller = x => { for (let n = x.parentElement; n; n = n.parentElement) { const { overflowY: o } = getComputedStyle(n); if ((o === "auto" || o === "scroll") && n.scrollHeight > n.clientHeight) return n; } return document.scrollingElement ?? document.documentElement; };

export default function drag(section) {
  let hold, lift;
  const rows = () => [...section.querySelectorAll("[data-queue-id]")].map(row => ({ id: row.dataset.queueId, row, rect: row.getBoundingClientRect() })), forget = () => { clearTimeout(hold?.timer); hold = undefined; };
  function begin() {
    const h = hold; forget(); if (!h?.row.isConnected) return;
    const slots = rows(), from = slots.findIndex(s => s.id === h.id); if (from < 0 || slots.length < 2) return;
    const on = scroller(section), move = still() ? "none" : `transform ${SETTLE}ms ease, opacity 160ms ease`;
    // Another order of the plan while a book is held makes the measured places wrong, so the book is let go.
    const eye = new MutationObserver(() => { if (rows().map(s => s.id).join("\n") !== slots.map(s => s.id).join("\n")) finish(false); }); eye.observe(section, { childList: true, subtree: true });
    lift = { ...h, sx: h.x, sy: h.y, slots, from, to: from, on, top: on.scrollTop, eye };
    for (const s of slots) s.row.style.transition = s.row === h.row ? "none" : move;
    h.row.classList.add("is-lifted"); section.classList.add("is-reordering"); lift.frame = requestAnimationFrame(edge);
  }
  // Which place the middle of the lifted book has reached. Books on its line are passed sideways, others up and down.
  function reached(cx, cy) {
    const own = lift.slots[lift.from].rect; let n = 0;
    lift.slots.forEach(({ rect: r }, i) => { if (i === lift.from) return; const line = Math.min(own.bottom, r.bottom) - Math.max(own.top, r.top) >= Math.min(own.height, r.height) / 2; if (line ? cx > r.left + r.width / 2 : cy > r.top + r.height / 2) n++; });
    return n;
  }
  function update() {
    const l = lift, dx = l.x - l.sx, dy = l.y - l.sy + l.on.scrollTop - l.top, own = l.slots[l.from].rect; l.row.style.transform = `translate(${dx}px, ${dy}px)`;
    const to = reached(own.left + own.width / 2 + dx, own.top + own.height / 2 + dy); if (to === l.to) return; l.to = to;
    const order = l.slots.filter((_, i) => i !== l.from); order.splice(to, 0, l.slots[l.from]);
    order.forEach((s, i) => { if (s.row === l.row) return; const home = l.slots[i].rect; s.row.style.transform = home === s.rect ? "" : `translate(${home.left - s.rect.left}px, ${home.top - s.rect.top}px)`; });
  }
  // Near the upper or lower edge the page scrolls along.
  function edge() {
    const l = lift; if (!l) return; const b = l.on === document.scrollingElement ? { top: 0, bottom: innerHeight } : l.on.getBoundingClientRect();
    const step = l.y < b.top + EDGE ? -Math.ceil(STEP * (b.top + EDGE - l.y) / EDGE) : l.y > b.bottom - EDGE ? Math.ceil(STEP * (l.y - b.bottom + EDGE) / EDGE) : 0;
    if (step) { const was = l.on.scrollTop; l.on.scrollTop = was + Math.sign(step) * Math.min(Math.abs(step), STEP); if (l.on.scrollTop !== was) update(); }
    l.frame = requestAnimationFrame(edge);
  }
  function finish(good) {
    const l = lift; lift = undefined; if (!l) return; cancelAnimationFrame(l.frame); l.eye.disconnect(); section.classList.remove("is-reordering");
    const drawn = l.row.getBoundingClientRect();
    // The app puts the list in order before this returns.
    if (good && l.to !== l.from) { section.value = `${l.id}\n${l.to}`; section.dispatchEvent(new Event("moved")); delete section.value; }
    for (const s of l.slots) { s.row.style.transition = "none"; s.row.style.transform = ""; }
    l.row.classList.remove("is-lifted"); const rest = () => { for (const s of l.slots) s.row.style.transition = ""; };
    if (!l.row.isConnected || still()) return rest();
    const home = l.row.getBoundingClientRect(); l.row.style.transform = `translate(${drawn.left - home.left}px, ${drawn.top - home.top}px)`; l.row.classList.add("is-settling"); void l.row.offsetWidth;
    for (const s of l.slots) s.row.style.transition = `transform ${SETTLE}ms ease, opacity 160ms ease`; l.row.style.transform = "";
    setTimeout(() => { l.row.classList.remove("is-settling"); rest(); }, SETTLE);
  }
  section.addEventListener("touchstart", e => {
    if (lift) return; forget(); if (e.touches.length !== 1) return;
    const row = e.target.closest(".continue-reading-book")?.closest("[data-queue-id]"); if (!row) return; const t = e.changedTouches[0];
    hold = { id: row.dataset.queueId, row, touch: t.identifier, x: t.clientX, y: t.clientY, timer: setTimeout(begin, HOLD) };
  }, { passive: true });
  section.addEventListener("touchmove", e => {
    if (hold) { const t = by(e.changedTouches, hold.touch); if (e.touches.length > 1 || t && Math.hypot(t.clientX - hold.x, t.clientY - hold.y) > SLOP) forget(); return; }
    if (!lift) return; e.preventDefault(); e.stopPropagation(); const t = by(e.changedTouches, lift.touch); if (t) { lift.x = t.clientX; lift.y = t.clientY; update(); }
  }, { passive: false });
  // A book that was held is not opened as well.
  section.addEventListener("touchend", e => { forget(); if (lift && by(e.changedTouches, lift.touch)) { e.preventDefault(); finish(true); } }, { passive: false });
  section.addEventListener("touchcancel", () => { forget(); finish(false); });
  // Android opens a menu when something is held.
  section.addEventListener("contextmenu", e => { if (hold || lift || e.target.closest("[data-queue-id] .continue-reading-book")) e.preventDefault(); });
}
