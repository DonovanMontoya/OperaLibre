import { useEffect, useRef, useState, type FormEvent } from "react";
import { LoaderCircle } from "lucide-react";
import {
  getChapterNotesSchedule,
  removeChapterNotesProvider,
  setChapterNotesProvider,
  setChapterNotesSchedule,
  type ChapterNotesProviderKind,
  type ChapterNotesSchedule,
  type ChapterNotesScheduleRule,
  type ChapterNotesStatus
} from "./api";
import { ExperimentSwitch } from "./ExperimentSwitch";
import { errorMessage } from "./formatting";

const DEFAULT_ANTHROPIC_MODEL = "claude-opus-5-5";
/** Ollama's address when it runs on the server itself. */
const LOCAL_ENDPOINT = "http://localhost:11434/v1";

/** A local model and a hosted service are one provider kind to the server; only the second needs a key. */
type ModelSource = "anthropic" | "local" | "service";

function savedSource(saved: ChapterNotesStatus["provider"]): ModelSource {
  if (!saved || saved.kind === "anthropic") return "anthropic";
  return saved.hasApiKey ? "service" : "local";
}

/** The owner's choice of the model that writes chapter notes. */
export function ChapterNotesProviderForm({ status, onSaved }: { status: ChapterNotesStatus; onSaved: (status: ChapterNotesStatus) => void }) {
  const saved = status.provider ?? null;
  const [source, setSource] = useState<ModelSource>(savedSource(saved));
  const kind: ChapterNotesProviderKind = source === "anthropic" ? "anthropic" : "openAiCompatible";
  const [model, setModel] = useState(saved?.model ?? DEFAULT_ANTHROPIC_MODEL);
  const [baseUrl, setBaseUrl] = useState(saved?.baseUrl ?? "");
  const [apiKey, setApiKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const keySaved = saved?.kind === kind && saved.hasApiKey;

  function chooseSource(next: ModelSource) {
    setSource(next);
    // Each choice starts from what was saved for it, or else its own defaults.
    const kept = savedSource(saved) === next ? saved : null;
    setModel(kept?.model ?? (next === "anthropic" ? DEFAULT_ANTHROPIC_MODEL : ""));
    setBaseUrl(kept?.baseUrl ?? (next === "local" ? LOCAL_ENDPOINT : ""));
    setApiKey("");
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onSaved(await setChapterNotesProvider({
        kind,
        model: model.trim() || undefined,
        baseUrl: kind === "openAiCompatible" ? baseUrl.trim() : undefined,
        // A local model takes no key, so one saved for another service is dropped.
        apiKey: source === "local" ? "" : apiKey.trim() || undefined
      }));
      setApiKey("");
    } catch (failure) {
      setError(errorMessage(failure, "Could not save the model."));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    setBusy(true);
    setError(null);
    try {
      onSaved(await removeChapterNotesProvider());
      setApiKey("");
    } catch (failure) {
      setError(errorMessage(failure, "Could not remove the model."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="chapter-notes-provider" onSubmit={event => void save(event)}>
      <fieldset disabled={busy}>
        <label>
          <span>Provider</span>
          <select value={source} onChange={event => chooseSource(event.target.value as ModelSource)}>
            <option value="anthropic">Anthropic (Claude), with an API key</option>
            <option value="local">Local model (Ollama, LM Studio)</option>
            <option value="service">Another OpenAI-compatible service</option>
          </select>
        </label>
        {kind === "openAiCompatible" ? (
          <label>
            <span>{source === "local" ? "Address, as the server reaches it" : "Endpoint"}</span>
            <input type="url" value={baseUrl} placeholder={source === "local" ? LOCAL_ENDPOINT : "https://api.example.com/v1"} onChange={event => setBaseUrl(event.target.value)} required />
          </label>
        ) : null}
        <label>
          <span>Model</span>
          <input value={model} placeholder={source === "anthropic" ? DEFAULT_ANTHROPIC_MODEL : source === "local" ? "The name Ollama or LM Studio lists" : undefined} onChange={event => setModel(event.target.value)} required={kind === "openAiCompatible"} />
        </label>
        {source === "local" ? (
          <p className="admin-experiment-detail">
            Chapter text goes only to this address. Change localhost if the model runs on another computer, or if this
            server runs in Docker. Set the model's context length to 32,000 tokens or more: Ollama uses 4,000 on
            graphics cards under 24 GB, which is less than a full chapter. If your model needs a key, choose Another
            OpenAI-compatible service.
          </p>
        ) : (
          <label>
            <span>API key</span>
            <input
              type="password"
              autoComplete="off"
              value={apiKey}
              placeholder={keySaved ? "Saved. Paste a new key to replace it." : ""}
              onChange={event => setApiKey(event.target.value)}
              required={!keySaved}
            />
          </label>
        )}
        {error ? <p className="admin-experiment-detail" role="alert">{error}</p> : null}
        <div className="admin-update-actions">
          <button type="submit">{busy ? <LoaderCircle size={15} className="spin-icon" /> : null}Save model</button>
          {saved ? <button type="button" className="quiet-button" onClick={() => void remove()}>Use transcripts only</button> : null}
        </div>
      </fieldset>
    </form>
  );
}

const SCHEDULE_POLL_MS = 15_000;

export function ChapterNotesSchedulePanel({ hasModel }: { hasModel: boolean }) {
  const form = useRef<HTMLFormElement>(null);
  const [schedule, setSchedule] = useState<ChapterNotesSchedule | null>(null);
  const [localTime, setLocalTime] = useState("02:00");
  const [booksPerRun, setBooksPerRun] = useState("2");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const adopted = useRef(false);
  const [loadError, setLoadError] = useState<string | null>(null);

  useEffect(() => {
    if (busy) return;
    let polling = new AbortController();
    let timer: number | undefined;
    // Timers can be suspended while hidden. Keep the deadline for a brief
    // switch, or refresh immediately after a missed or interrupted read.
    let nextPollAt = 0;

    function scheduleRefresh(delay = SCHEDULE_POLL_MS) {
      const { signal } = polling;
      nextPollAt = Date.now() + delay;
      timer = window.setTimeout(() => refresh(signal), delay);
    }

    function pause() {
      window.clearTimeout(timer);
      polling.abort();
    }

    async function refresh(signal: AbortSignal) {
      if (signal.aborted || document.hidden) return;
      nextPollAt = 0;
      try {
        const next = await getChapterNotesSchedule(signal);
        if (signal.aborted) return;
        setSchedule(next);
        setLoadError(null);
        if (!adopted.current) {
          adopted.current = true;
          setLocalTime(next.localTime);
          setBooksPerRun(String(next.booksPerRun));
        }
      } catch (failure) {
        if (!signal.aborted) setLoadError(errorMessage(failure, "Could not load the schedule."));
      }
      if (!signal.aborted) scheduleRefresh();
    }

    function visibilityChanged() {
      if (document.hidden) pause();
      else if (polling.signal.aborted) {
        polling = new AbortController();
        const remaining = nextPollAt - Date.now();
        if (remaining > 0) scheduleRefresh(Math.min(remaining, SCHEDULE_POLL_MS));
        else void refresh(polling.signal);
      }
    }

    if (document.hidden) pause();
    else void refresh(polling.signal);
    document.addEventListener("visibilitychange", visibilityChanged);
    return () => {
      document.removeEventListener("visibilitychange", visibilityChanged);
      pause();
    };
  }, [busy]);

  async function save(rule: ChapterNotesScheduleRule) {
    setBusy(true);
    setError(null);
    try {
      setSchedule(await setChapterNotesSchedule(rule));
    } catch (failure) {
      setError(errorMessage(failure, "Could not save the schedule."));
    } finally {
      setBusy(false);
    }
  }

  const timeZone = schedule?.timeZone || Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  const draft = { localTime, timeZone, booksPerRun: Number(booksPerRun) };

  function toggle() {
    if (!schedule) return;
    if (schedule.enabled) {
      void save({ ...schedule, enabled: false });
    } else if (form.current?.reportValidity()) {
      void save({ ...draft, enabled: true });
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (schedule) void save({ ...draft, enabled: schedule.enabled });
  }

  return (
    <div className="experiment-block">
      <div className="experiment-block-head">
        <h3>Schedule chapter note generation</h3>
        {schedule ? (
          <div className="experiment-head-control">
            <span>{schedule.enabled ? (hasModel ? "On" : "Paused") : "Off"}</span>
            <ExperimentSwitch
              label="Schedule chapter note generation"
              checked={schedule.enabled}
              disabled={busy || (!schedule.enabled && !hasModel)}
              onChange={toggle}
            />
          </div>
        ) : null}
      </div>
      <p className="admin-experiment-detail">
        Queue books with missing chapter notes. Books need a follow-along map or the transcription add-on.
        They run one at a time and may finish after the scheduled start.
      </p>
      {!hasModel ? <p className="admin-experiment-detail">Save a model to run the schedule.</p> : null}
      {schedule?.nextRunAt && hasModel ? (
        <p className="admin-experiment-detail">Next run {new Date(schedule.nextRunAt).toLocaleString(undefined, { timeZone })} ({timeZone})</p>
      ) : null}
      {schedule?.lastQueued != null ? (
        <p className="admin-experiment-detail">Last run queued {schedule.lastQueued} {schedule.lastQueued === 1 ? "book" : "books"}.</p>
      ) : null}
      {schedule?.lastError ? <p className="admin-experiment-detail">{schedule.lastError}</p> : null}
      {error || loadError ? <p className="admin-experiment-detail" role="alert">{error ?? loadError}</p> : null}
      {schedule ? (
        <form ref={form} className="chapter-notes-provider" onSubmit={submit}>
          <fieldset disabled={busy}>
            <label>
              <span>Start time ({timeZone})</span>
              <input type="time" value={localTime} onChange={event => setLocalTime(event.target.value)} required />
            </label>
            <label>
              <span>Books per run</span>
              <input type="number" min="1" max="100" value={booksPerRun} onChange={event => setBooksPerRun(event.target.value)} required />
            </label>
            <div className="admin-update-actions">
              <button type="submit" disabled={
                (schedule.enabled && !hasModel) ||
                (draft.localTime === schedule.localTime && draft.booksPerRun === schedule.booksPerRun)
              }>Save schedule</button>
            </div>
          </fieldset>
        </form>
      ) : null}
    </div>
  );
}
