import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useModalFocus } from "./useModalFocus";
import { KeyRound, Plus, X, BookOpen, ChevronRight, CloudDownload, LayoutGrid, List, LoaderCircle, RefreshCcw, Search } from "lucide-react";
import { connectLibroAccount, disconnectLibroAccount, getBooks, getLibroAccount, importLibroPurchase, refreshLibroAccount, renameLibroAccount } from "./api";
import { errorMessage } from "./formatting";
import type { Book, JobStatus, LibroAccountStatus, LibroAccountSummary } from "./types";
import { libroDeviceBackend, cancelLibroDevice } from "./libroDevice";
import { libroCoverURL } from "./libroDevicePolicy";
import { getDeviceBooks } from "./localLibrary";
import { getOfflineCoverUrl } from "./offline";
import { StoreBookDetails } from "./StoreBookDetails";
import { libroBookFacts, type LibroPurchase } from "./storeBookFacts";

function LibroCover({ book, device }: { book: LibroPurchase; device: boolean }) {
  const [local, setLocal] = useState<string | null>(null);
  const [failed, setFailed] = useState<string[]>([]);
  useEffect(() => {
    let stopped = false;
    let ownedURL: string | null = null;
    setLocal(null);
    setFailed([]);
    const imported = device && book.localBookId ? getDeviceBooks().find(item => item.id === book.localBookId) : null;
    if (imported) void getOfflineCoverUrl(imported).then(url => {
      ownedURL = url;
      if (!stopped) setLocal(url);
      else if (url?.startsWith("blob:")) URL.revokeObjectURL(url);
    }).catch(() => undefined);
    return () => { stopped = true; if (ownedURL?.startsWith("blob:")) URL.revokeObjectURL(ownedURL); };
  }, [device, book.localBookId, book.cover_url]);
  const remote = libroCoverURL(book.cover_url);
  const cover = local && !failed.includes(local) ? local : remote && !failed.includes(remote) ? remote : null;
  return <div className="libro-purchase-cover">
    <span className="libro-cover-fallback" aria-hidden="true"><BookOpen size={28} /><span>{book.title}</span></span>
    {cover ? <img src={cover} alt="" loading="lazy" referrerPolicy="no-referrer" onError={() => setFailed(previous => [...previous, cover])} /> : null}
  </div>;
}

const serverBackend = { rename: renameLibroAccount, status: getLibroAccount, connect: connectLibroAccount, disconnect: disconnectLibroAccount,
  refresh: refreshLibroAccount, import: importLibroPurchase, books: getBooks };

const active = (job: JobStatus) => job.status === "running" || job.status === "queued";

function LibroNickname({ account, busy, onSave, onCancel }: { account: LibroAccountSummary; busy: boolean; onSave: (nickname: string) => void; onCancel: () => void }) {
  const [nickname, setNickname] = useState(account.nickname ?? "");
  useEffect(() => { setNickname(account.nickname ?? ""); }, [account.nickname]);
  return <form className="libro-nickname" onSubmit={event => { event.preventDefault(); onSave(nickname.trim()); }}>
    <label>Nickname<input aria-label={`Nickname for ${account.email}`} value={nickname} maxLength={80} placeholder="e.g. Personal" disabled={busy} onChange={event => setNickname(event.target.value)} /></label>
    <button type="submit" disabled={busy || nickname.trim() === (account.nickname ?? "")}>Save nickname</button>
    <button type="button" disabled={busy} onClick={onCancel}>Cancel</button>
  </form>;
}

/** A store's heading in Get books, with the way to its Settings beside it. */
export function StoreHeading({ store, connected, onOpenSettings }: { store: string; connected: boolean; onOpenSettings?: () => void; }) {
  return <>
    <div><h2>{store}</h2>{!connected ? <p>Connect your account in Settings to browse your purchases.</p> : null}</div>
    {onOpenSettings ? <button type="button" className="purchase-settings-link" aria-label={connected ? `${store} accounts & settings` : "Open Settings"} onClick={onOpenSettings}>{connected ? "Accounts & settings" : "Open Settings"} <ChevronRight size={14} /></button> : null}
  </>;
}

export type LibroPurchaseCounts = {
  shown: number;
  total: number;
  filterEmail: string | null;
  search: string;
};

export function LibroCatalog({ filterEmail, hidden = false, mode = "full", polling = true, onAccountsChanged, onBooksChanged, onOpenBook, onOpenSettings, searchQuery, sortMode = "title", reversed = false, refreshKey = 0, device = false, viewMode, iosShelf = false, onPurchaseCountsChanged }: {
  filterEmail?: string | null;
  hidden?: boolean;
  mode?: "full" | "catalog" | "management";
  polling?: boolean;
  onAccountsChanged?: (accounts: LibroAccountSummary[]) => void;
  device?: boolean;
  refreshKey?: number;
  onBooksChanged: (books: Book[]) => void;
  onOpenBook?: (id: string) => void;
  onOpenSettings?: () => void;
  searchQuery?: string;
  sortMode?: string;
  reversed?: boolean;
  viewMode?: "grid" | "list" | "compact";
  iosShelf?: boolean;
  onPurchaseCountsChanged?: (counts: LibroPurchaseCounts) => void;
}) {
  const backend = device ? libroDeviceBackend : serverBackend;
  const [account, setAccount] = useState<LibroAccountStatus | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [accountFilter, setAccountFilter] = useState("all");
  const [reconnect, setReconnect] = useState(false);
  const [managing, setManaging] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [detailsKey, setDetailsKey] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pollError, setPollError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [view, setView] = useState<"grid" | "list">("list");
  const activeView = viewMode ?? view;
  const [refreshTick, setRefreshTick] = useState(0);
  const booksChanged = useRef(onBooksChanged);
  booksChanged.current = onBooksChanged;
  const completed = useRef(new Set<string>());

  useEffect(() => {
    if (!polling) return;
    let stopped = false;
    let inFlight = false;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      if (document.hidden || inFlight) return;
      inFlight = true;
      let delay = 15000;
      try {
        const next = await backend.status();
        if (stopped) return;
        setAccount(next);
        setPollError(null);
        if (next.jobs.some(active)) delay = 2000;
        const newDownloads = next.jobs.filter(job => job.kind === "libro-download" && job.status === "completed" && !completed.current.has(job.id));
        if (newDownloads.length) {
          const books = await backend.books();
          if (stopped) return;
          booksChanged.current(books);
          newDownloads.forEach(job => completed.current.add(job.id));
        }
      } catch (err) {
        if (!stopped) setPollError(errorMessage(err, "Could not load Libro.fm."));
        delay = 5000;
      } finally {
        inFlight = false;
        if (!stopped && !document.hidden) timer = setTimeout(() => void poll(), delay);
      }
    }
    const onVisibilityChange = () => {
      if (!document.hidden) {
        clearTimeout(timer);
        void poll();
      }
    };
    void poll();
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      stopped = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [refreshTick, refreshKey, backend, polling]);

  async function act(key: string, action: () => Promise<unknown>) {
    setBusy(key);
    setError(null);
    try {
      await action();
      setAccount(await backend.status());
      setRefreshTick(tick => tick + 1);
      if (key === "connect") setReconnect(false);
      if (key === "rename") setEditing(null);
    } catch (err) {
      setError(errorMessage(err, "Libro.fm could not complete the request."));
    } finally {
      if (key === "connect") setPassword("");
      setBusy(null);
    }
  }

  const accountsChanged = useRef(onAccountsChanged);
  accountsChanged.current = onAccountsChanged;
  const accounts = useMemo<LibroAccountSummary[]>(
    () => account?.accounts ?? (account?.email ? [{ email: account.email, syncedAt: account.syncedAt }] : []),
    [account]
  );
  useEffect(() => {
    if (account) accountsChanged.current?.(accounts);
  }, [account, accounts]);
  useEffect(() => {
    if (accountFilter !== "all" && account && !accounts.some(item => item.email === accountFilter)) setAccountFilter("all");
  }, [account, accountFilter, accounts]);
  const selectedEmail = filterEmail === undefined ? (accountFilter === "all" ? null : accountFilter) : filterEmail;
  const needle = (searchQuery ?? query).trim().toLocaleLowerCase();
  const books = (account?.books ?? []).filter(book => selectedEmail === null || (book.accountEmail ?? account?.email) === selectedEmail).filter(book => `${book.title} ${book.authors.join(" ")} ${book.audiobook_info.narrators.join(" ")} ${book.isbn}`.toLocaleLowerCase().includes(needle)).sort((a, b) => {
    const comparison = sortMode === "duration" ? (b.audiobook_info.duration ?? 0) - (a.audiobook_info.duration ?? 0)
      : sortMode === "author" ? a.authors.join(", ").localeCompare(b.authors.join(", ")) : a.title.localeCompare(b.title);
    return reversed ? -comparison : comparison;
  });
  const shownPurchaseCount = books.length;
  const totalPurchaseCount = account?.books.length;
  useEffect(() => {
    if (totalPurchaseCount === undefined) return;
    onPurchaseCountsChanged?.({ shown: shownPurchaseCount, total: totalPurchaseCount, filterEmail: selectedEmail, search: needle });
  }, [onPurchaseCountsChanged, totalPurchaseCount, shownPurchaseCount, selectedEmail, needle]);

  const purchaseKey = (book: LibroPurchase) => `${book.accountEmail ?? ""}:${book.isbn}`;
  const accountLabel = (book: LibroPurchase) => { const email = book.accountEmail ?? account?.email ?? null; return accounts.find(item => item.email === email)?.nickname || email; };
  const detailsBook = detailsKey ? account?.books.find(book => purchaseKey(book) === detailsKey) ?? null : null;
  // The list row and the details page share one action, so either shows the same import state.
  function purchaseState(book: LibroPurchase) {
    const job = account?.jobs.find(job => job.kind === "libro-download" && job.targetId?.endsWith(`:${book.isbn}`));
    const importing = !!job && active(job);
    const addLabel = device ? "Download" : iosShelf ? "Add to server" : "Import";
    const action = book.localBookId ? <button type="button" aria-label={`Open ${book.title}`} onClick={() => { setDetailsKey(null); onOpenBook?.(book.localBookId!); }} disabled={!onOpenBook}><BookOpen size={15} /> Open</button>
      : device && importing ? <button type="button" aria-label={`Cancel download of ${book.title}`} disabled={!!busy} onClick={() => void act("cancel", () => cancelLibroDevice(book.isbn))}>Cancel</button>
      : <button type="button" aria-label={`${addLabel} ${book.title}`} disabled={!!busy || importing} onClick={() => void act(book.isbn, () => backend.import(book.isbn, book.accountEmail))}>{importing || busy === book.isbn ? <LoaderCircle size={15} className="spin-icon" /> : <CloudDownload size={15} />} {importing ? "Adding…" : addLabel}</button>;
    return { job, importing, action };
  }
  const refreshJob = account?.jobs.find(job => job.kind === "libro-refresh");
  const loadingLibrary = !!refreshJob && active(refreshJob);
  const feedback = <>
    {error || pollError ? <p className="libro-catalog-error" role="alert">{error ?? pollError}</p> : null}
    {account?.connected && refreshJob?.status === "failed" ? <p className="libro-catalog-error" role="alert">
      {/* Beside its Reconnect action the catalog keeps the notice to one line;
          the account settings it opens show the full reason. */}
      {mode === "catalog" && onOpenSettings
        ? <span>Libro.fm refresh failed.<span className="sr-only"> {refreshJob.error}</span></span>
        : <span>{refreshJob.error ?? "Library refresh failed. Try reconnecting."}</span>}
      {mode === "catalog" && onOpenSettings ? <button type="button" className="libro-error-action" onClick={onOpenSettings}>Reconnect <ChevronRight size={14} /></button> : null}
    </p> : null}
  </>;
  const refreshButton = <button type="button" className="libro-refresh-action" aria-label="Refresh all accounts" title="Refresh all accounts" disabled={!!busy || loadingLibrary} aria-busy={loadingLibrary || busy === "refresh"} onClick={() => void act("refresh", backend.refresh)}>{loadingLibrary || busy === "refresh" ? <LoaderCircle size={15} className="spin-icon" /> : <RefreshCcw size={15} />}<span>Refresh all accounts</span></button>;
  const managementContent = <div className="libro-management">
    {account?.connected && !reconnect ? <>
      <div className="libro-account-list">{accounts.map(item => <article key={item.email}>
        <div className="libro-account-identity"><KeyRound size={16} /><div><strong>{item.nickname || item.email}</strong>{item.nickname ? <small>{item.email}</small> : null}<small>Connected</small></div></div>
        {editing === item.email ? <LibroNickname account={item} busy={!!busy} onSave={nickname => void act("rename", () => backend.rename(item.email, nickname))} onCancel={() => setEditing(null)} /> : <div className="libro-catalog-actions">
          <button type="button" disabled={!!busy} onClick={() => { setEmail(item.email); setPassword(""); setReconnect(true); }}>Reconnect</button>
          <button type="button" aria-label={`Rename ${item.email}`} disabled={!!busy} onClick={() => setEditing(item.email)}>Rename</button>
          <button type="button" className="danger" aria-label={`Disconnect ${item.email}`} disabled={!!busy || account.jobs.some(active)} onClick={() => void act("disconnect", () => backend.disconnect(item.email))}>Disconnect</button>
        </div>}
      </article>)}</div>
      <div className="libro-catalog-actions libro-management-actions">
        <button type="button" className="libro-primary-action" disabled={!!busy} onClick={() => { setEmail(""); setPassword(""); setReconnect(true); }}><Plus size={15} /> Add Libro.fm account</button>
        {refreshButton}
      </div>
    </> : null}
    {account && (!account.connected || reconnect) ? <form className="libro-connect" onSubmit={event => { event.preventDefault(); void act("connect", () => backend.connect(email, password)); }}>
      <label>Email<input type="email" autoComplete="username" value={email} onChange={event => setEmail(event.target.value)} required disabled={!!busy} /></label>
      <label>Password<input type="password" autoComplete="current-password" value={password} onChange={event => setPassword(event.target.value)} required disabled={!!busy} /></label>
      <div className="libro-catalog-actions"><button type="submit" className="libro-primary-action" disabled={!!busy}>{busy === "connect" ? <LoaderCircle size={15} className="spin-icon" /> : <KeyRound size={15} />} Connect Libro.fm</button>
      {account.connected ? <button type="button" disabled={!!busy} onClick={() => { setReconnect(false); setPassword(""); }}>Cancel</button> : null}</div>
      <p>{device ? "Your sign-in goes directly from this device to Libro.fm. The token is kept in native secure storage, not sent to your server. This device connection and its cached purchases are shared by anyone using this app on this device. Disconnect before handing the device to another person." : "Your sign-in is sent to Libro.fm through this server. Only the connection token is saved. Your purchase list is private to your OperaLibre account; imported audio joins this server’s library."}</p>
    </form> : null}
    {!account && !pollError ? <p role="status">Loading your connection…</p> : null}
    {feedback}
  </div>;
  if (mode === "management") return <section className="libro-catalog" aria-label="Libro.fm accounts">{managementContent}</section>;
  return <section className="libro-catalog" aria-label="Libro.fm library" aria-hidden={managing ? true : undefined} style={hidden ? { display: "none" } : undefined}>
    <header className="libro-catalog-head">
      {mode === "full" ? <div className="libro-connection-row">
        <div className="libro-connection-copy"><KeyRound size={16} /><div><strong>Libro.fm</strong><small>{busy === "connect" ? "Connecting…" : !account ? "Loading connection…" : !account.connected ? "Connect your account" : refreshJob?.status === "failed" ? "Connection needs attention" : accounts.length === 1 && accounts[0].nickname ? `${accounts[0].nickname} · Connected` : `${accounts.length} connected account${accounts.length === 1 ? "" : "s"}`}</small></div></div>
        <div className="libro-sidebar-actions"><button type="button" className={account?.connected ? undefined : "libro-primary-action"} aria-label={account?.connected ? "Manage Libro.fm" : "Connect Libro.fm"} disabled={!account || !!busy} onClick={() => setManaging(true)}>{account?.connected ? "Manage" : "Connect"}</button>{account?.connected ? refreshButton : null}</div>
      </div> : <>
        <StoreHeading store="Libro.fm" onOpenSettings={onOpenSettings} connected={!!account?.connected} />
      </>}
    </header>
    {!account && !pollError && mode === "catalog" ? <p role="status">Loading your connection…</p> : null}
    {!managing ? feedback : null}
    {managing ? <LibroManagementDialog onClose={() => { setManaging(false); setReconnect(false); setEditing(null); setPassword(""); }}>{managementContent}</LibroManagementDialog> : null}
    {account?.connected ? <>
      {filterEmail === undefined && accounts.length > 1 ? <label className={mode === "catalog" ? "purchase-account-filter libro-account-filter" : "libro-account-filter"}><span className="purchase-control-label">Account</span><select aria-label="Libro.fm account" value={accountFilter} onChange={event => setAccountFilter(event.target.value)}><option value="all">All Libro.fm accounts</option>{accounts.map(item => <option key={item.email} value={item.email}>{item.nickname || item.email}</option>)}</select></label> : null}
      {searchQuery === undefined ? <label className="libro-catalog-search"><Search size={15} /><input type="search" aria-label="Search Libro.fm purchases" placeholder="Search your purchases…" value={query} onChange={event => setQuery(event.target.value)} /></label> : null}
      {mode !== "catalog" || loadingLibrary ? <div className="libro-view-toolbar">
        <p className="libro-catalog-summary" role="status">{loadingLibrary ? "Loading your Libro.fm library…" : `${books.length} of ${account.books.length} purchases`}</p>
        {viewMode === undefined ? <div className="libro-view-toggle" role="group" aria-label="Purchase layout">
          <button type="button" aria-label="Cover grid" aria-pressed={view === "grid"} onClick={() => setView("grid")}><LayoutGrid size={18} /></button>
          <button type="button" aria-label="Compact list" aria-pressed={view === "list"} onClick={() => setView("list")}><List size={18} /></button>
        </div> : null}
      </div> : null}
      {!books.length && !loadingLibrary ? <p className="libro-catalog-empty">{needle ? "No purchases match your search." : account.syncedAt ? "No audiobooks found in this account." : "Refresh your library to load your purchases."}</p> : null}
      <ul className={`libro-purchases purchase-book-list purchase-book-list--${activeView} libro-purchases--${activeView}`}>{books.map(book => {
        const { job, importing, action } = purchaseState(book);
        const authors = book.authors.join(", ");
        const narrators = book.audiobook_info.narrators;
        const credits = narrators.length ? `Narrated by ${narrators.join(", ")}` : book.isbn;
        return <li className="purchase-book-row" key={purchaseKey(book)}>
          <LibroCover book={book} device={device} />
          <div className="libro-purchase-copy"><h3><button type="button" className="purchase-book-open" aria-haspopup="dialog" onClick={() => setDetailsKey(purchaseKey(book))}>{book.title}</button></h3>
            <small className="libro-purchase-account"><span className="purchase-provider-tag">Libro.fm</span> <span className="libro-purchase-account-name">{accountLabel(book)}</span></small>
            {iosShelf ? <p>{[authors, credits].filter(Boolean).join("\u00a0· ")}</p> : <><p>{authors}</p><small>{credits}</small></>}
            {book.localBookId ? <span className="libro-owned-status">In library</span> : null}
            {job && importing ? <p role="status">{job.progress?.step ?? "Queued for import…"}</p> : job?.status === "failed" ? <p className="libro-catalog-error">{job.error ?? "Import failed. Try again."}</p> : null}
          </div>
          {action}
        </li>;
      })}</ul>
      {detailsBook ? (() => {
        const { job, importing, action } = purchaseState(detailsBook);
        return <StoreBookDetails facts={libroBookFacts(detailsBook, accountLabel(detailsBook))} cover={<LibroCover book={detailsBook} device={device} />} action={action}
          status={error ? <p className="store-book-error" role="alert">{error}</p> : job && importing ? <p className="store-book-status" role="status">{job.progress?.step ?? "Queued for import…"}</p> : job?.status === "failed" ? <p className="store-book-error" role="alert">{job.error ?? "Import failed. Try again."}</p> : null}
          hint={detailsBook.localBookId ? `This book is ${device ? "on this device" : "on your server"}. Open it to start listening.` : device ? "Download it from Libro.fm to listen on this device, even offline." : "Not on your server yet. Import it from Libro.fm to listen on every device and keep your place in sync."}
          onClose={() => setDetailsKey(null)} />;
      })() : null}
    </> : null}
  </section>;
}

function LibroManagementDialog({ children, onClose }: { children: ReactNode; onClose: () => void; }) {
  const dialogRef = useModalFocus<HTMLElement>(onClose);
  return createPortal(<div className="modal-scrim libro-management-scrim" role="presentation"><section ref={dialogRef} tabIndex={-1} className="modal-card libro-catalog libro-management-dialog" role="dialog" aria-modal="true" aria-labelledby="libro-management-title">
    <div className="modal-head"><h2 id="libro-management-title">Libro.fm accounts</h2><button type="button" className="icon-button" aria-label="Close Libro.fm management" onClick={onClose}><X size={18} /></button></div>
    {children}
  </section></div>, document.body);
}
