import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { ApiError, getLibraryMove, isNetworkError, startLibraryMove, validateLibraryMove, type LibraryMove } from "./api";
import { errorMessage } from "./formatting";

function MoveError({ title, message, id }: { title: string; message: string; id?: string }) {
  return <div className="admin-message error" role="alert" id={id}>
    <AlertTriangle size={18} aria-hidden="true" />
    <div><strong>{title}</strong><div>{message}</div></div>
  </div>;
}

export function LibraryMoveSettings() {
  const [info, setInfo] = useState<LibraryMove | null>(null);
  const [destination, setDestination] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [conflict, setConflict] = useState<{ message: string; libraryRoot?: string }>();
  const [pathError, setPathError] = useState("");
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      try {
        const status = await getLibraryMove();
        if (!active) return;
        setInfo(status);
        setConflict(previous => status.state !== "moving" && previous?.libraryRoot === status.libraryRoot ? previous : undefined);
        setError("");
        if (status.state === "moving") timer = setTimeout(refresh, 750);
      } catch (err) {
        if (!active) return;
        if (!isNetworkError(err)) {
          setError(errorMessage(err, "Could not load the library location."));
        } else {
          setError("Waiting for the server to reconnect…");
          timer = setTimeout(refresh, 3000);
        }
      }
    }
    void refresh();
    return () => { active = false; clearTimeout(timer); };
  }, [revision]);

  async function move() {
    setSending(true);
    setConflict(undefined);
    setPathError("");
    setError("");
    try {
      if (!confirming) {
        const path = await validateLibraryMove(destination.trim());
        setDestination(path.destination);
        setConfirming(true);
        return;
      }
      const next = await startLibraryMove(destination.trim());
      setInfo(next);
      setConfirming(false);
      setDestination("");
      setRevision(value => value + 1);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        setConflict({ message: err.message, libraryRoot: info?.libraryRoot });
        setConfirming(false);
        setInfo(null);
        setRevision(value => value + 1);
        return;
      }
      if (isNetworkError(err)) {
        // A lost response may follow a successful submission.
        // Recover via GET so a lost response never submits a second move.
        setConfirming(false);
        setInfo(null);
        setRevision(value => value + 1);
      }
      if (err instanceof ApiError && err.status === 400) {
        setPathError(err.message);
        setConfirming(false);
      } else {
        setError(errorMessage(err, "Could not validate or start the library move."));
      }
    } finally {
      setSending(false);
    }
  }

  const locationError = error || conflict?.message;
  const moving = info?.state === "moving";
  const percent = moving && info.totalBytes > 0 ? Math.floor(100 * info.completedBytes / info.totalBytes) : undefined;
  return (
    <section className="admin-card admin-library-location">
      <h2>Library location</h2>
      {info && <p>Current server folder <code>{info.libraryRoot}</code></p>}
      {moving && <div role="status">
        <p>Moving the library to <code>{info.destination}</code></p>
        <progress aria-label="Library move progress" max={100} value={percent} />
        <p>{percent === undefined ? "Preparing the move…" : percent === 100 ? "Switching to the verified copy…" : `Copying and verifying files · ${percent}%`}</p>
      </div>}
      {info?.state === "complete" && <p role="status">Library moved. Check a book before removing the original folder.</p>}
      {info?.state === "failed" && <MoveError title="Library move failed" message={info.message} />}
      {locationError && <MoveError title="Library location error" message={locationError} />}
      {info && !moving && (
        <form className="libro-folder-form" onSubmit={event => {
          event.preventDefault();
          void move();
        }}>
          <label htmlFor="library-destination">New folder on the server</label>
          <input id="library-destination" value={destination} onChange={event => { setDestination(event.target.value); setPathError(""); }}
            disabled={confirming || sending} required autoComplete="off" spellCheck={false}
            aria-invalid={Boolean(pathError)} aria-describedby={pathError ? "library-path-error library-move-help" : "library-move-help"} />
          {pathError && <MoveError id="library-path-error" title="Cannot use this folder" message={pathError} />}
          <p id="library-move-help">{confirming
            ? "Confirm to copy your library to this folder and use it for future playback and imports. Listening continues during the move. Your original files are kept."
            : "Enter the full path to a folder on this server or a mounted drive. Choose a new or empty folder whose parent already exists."}</p>
          <div className="libro-actions">
            <button type="submit" disabled={!destination.trim() || sending}>
              {sending ? (confirming ? "Starting move…" : "Checking folder…") : confirming ? "Confirm move" : "Move library"}
            </button>
            {confirming && <button type="button" disabled={sending} onClick={() => setConfirming(false)}>Cancel</button>}
          </div>
        </form>
      )}
    </section>
  );
}
