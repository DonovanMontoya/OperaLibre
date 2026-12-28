import { groupAudibleBooks } from "./audibleBooks";
import { type Dispatch, type SetStateAction, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { supportsLibroDevice } from "./libroDevice";
import type {
  AuthUser,
  JobStatus,
  LibationBook,
  LibationDownloadRequest,
  LibationStatus,
  LibroAccountSummary
} from "./types";
import { errorMessage, formatLibationMessage } from "./formatting";
import { isPendingJob, jobSummary, reconcileLibationJobs } from "./jobLabels";
import { canCheckAudible } from "./libationState";
import {
  getJob,
  getLibationAccess,
  getLibationBooks,
  getLibationStatus,
  getMe,
  liberateAllLibationBooks,
  liberateLibationBook,
  listJobs,
  listLibationRequests,
  requestLibationBook,
  syncLibationLibrary
} from "./api";
import type { ServerCapabilities } from "./serverCapabilities";
import type { LibrarySource, SortMode } from "./shelfSort";

const LIBATION_CONFIRM_TIMEOUT_MS = 12_000;
const LIBATION_READER_DOWNLOAD_TIMEOUT_MS = 60 * 60 * 1000;

export function usePurchases({
  capabilities,
  currentUser,
  demoMode,
  isOperaLibre,
  libationBooks,
  libationBooksLoaded,
  librarySource,
  loadBooks,
  localMode,
  native,
  onCurrentUserChanged,
  searchQuery,
  setLibationBooks,
  setLibationBooksLoaded,
  sortMode,
  sortReversed
}: {
  capabilities: ServerCapabilities;
  currentUser: AuthUser;
  demoMode: boolean;
  isOperaLibre: boolean;
  libationBooks: LibationBook[];
  libationBooksLoaded: boolean;
  librarySource: LibrarySource;
  loadBooks: () => Promise<void>;
  localMode: boolean;
  native: boolean;
  onCurrentUserChanged: (user: AuthUser) => void;
  searchQuery: string;
  setLibationBooks: Dispatch<SetStateAction<LibationBook[]>>;
  setLibationBooksLoaded: Dispatch<SetStateAction<boolean>>;
  sortMode: SortMode;
  sortReversed: boolean;
}) {
  const [libroRefreshKey, setLibroRefreshKey] = useState(0);
  const [libroDestination, setLibroDestination] = useState<"server" | "device">("server");
  const libroOnDevice = localMode || !isOperaLibre || libroDestination === "device";
  const libroAvailable = (!localMode && isOperaLibre) || supportsLibroDevice();
  const [libationStatus, setLibationStatus] = useState<LibationStatus | null>(null);
  const [libationDownloadRequests, setLibationDownloadRequests] = useState<LibationDownloadRequest[]>([]);
  const libationDownloadRequestsRef = useRef<LibationDownloadRequest[]>([]);
  const libationRequestsLoadedRef = useRef(false);
  const [libationLoading, setLibationLoading] = useState(false);
  const [libationError, setLibationError] = useState<string | null>(null);
  const [libationStatusError, setLibationStatusError] = useState<string | null>(null);
  const libationCatalogGenerationRef = useRef(0);
  const libationAccountGenerationRef = useRef(0);
  const [libationRequests, setLibationRequests] = useState<Set<string>>(new Set());
  const [libationAllPending, setLibationAllPending] = useState(false);
  const [libationJobs, setLibationJobs] = useState<JobStatus[]>([]);
  const libationJobsRef = useRef<JobStatus[]>([]);
  const libationJobsGenerationRef = useRef(0);
  const [libationFinalizingAsins, setLibationFinalizingAsins] = useState<Set<string>>(new Set());
  const [libationFinalizationFailures, setLibationFinalizationFailures] = useState<Set<string>>(new Set());
  const libationFinalizationStartedRef = useRef<Map<string, number>>(new Map());
  const [libationRefreshPending, setLibationRefreshPending] = useState(false);
  const [purchaseAccountFilter, setPurchaseAccountFilter] = useState("all");
  const [libroAccounts, setLibroAccounts] = useState<LibroAccountSummary[] | null>(null);
  useEffect(() => { setPurchaseAccountFilter("all"); setLibroAccounts(null); }, [libroOnDevice, currentUser.id]);
  const [audibleAccountFilter, setAudibleAccountFilter] = useState("all");
  const libationMessage = formatLibationMessage(libationStatus);
  const brokenLibationAccounts = libationStatus?.accounts.filter((account) => !account.authenticated) ?? [];
  const pendingLibationJobs = libationJobs.filter(isPendingJob);
  const displayedLibationJobs = pendingLibationJobs.length > 0 ? pendingLibationJobs : libationJobs.slice(0, 1);
  const refreshLibationJob = pendingLibationJobs.find((job) => job.kind === "libation-sync");
  const downloadAllLibationJob = pendingLibationJobs.find((job) => job.kind === "libation-liberate-all");
  const isRefreshingAudible = libationRefreshPending || !!refreshLibationJob;
  const canBrowseLibation = capabilities.imports && (currentUser.isAdmin || (native && !!libationStatus?.enabled));
  const showAudiblePurchases = librarySource === "audible" || (librarySource === "all" && canBrowseLibation && !purchaseAccountFilter.startsWith("libro:"));

  const audibleAccountLabels = useMemo(() => {
    const labels = new Map<string, string>();
    for (const account of libationStatus?.accounts ?? []) {
      if (account.name?.trim()) labels.set(account.id, account.name.trim());
    }
    for (const book of libationBooks) {
      if (!labels.has(book.profileId)) labels.set(book.profileId, book.profileName);
    }
    return labels;
  }, [libationBooks, libationStatus?.accounts]);

  const groupedLibationBooks = useMemo(() => groupAudibleBooks(libationBooks), [libationBooks]);
  const visibleLibationBooks = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    const selectedAccount = librarySource === "all" ? (purchaseAccountFilter.startsWith("audible:") ? purchaseAccountFilter.slice(8) : "all") : audibleAccountFilter;
    const accountBooks = selectedAccount === "all"
      ? groupedLibationBooks
      : groupedLibationBooks.filter((book) => book.accounts.some(account => account.profileId === selectedAccount));
    const filtered = query
      ? accountBooks.filter((book) =>
          [book.title, book.subtitle, book.authors, book.narrators]
            .filter(Boolean)
            .some((field) => field!.toLowerCase().includes(query))
        )
      : accountBooks;

    const sorted = [...filtered].sort((a, b) => {
      if (sortMode === "account") {
        const aLabel = audibleAccountLabels.get(a.profileId) ?? a.profileName;
        const bLabel = audibleAccountLabels.get(b.profileId) ?? b.profileName;
        return aLabel.localeCompare(bLabel) || a.title.localeCompare(b.title);
      }
      if (sortMode === "author") {
        return (a.authors ?? "").localeCompare(b.authors ?? "") || a.title.localeCompare(b.title);
      }
      if (sortMode === "duration") {
        return (b.lengthMinutes ?? 0) - (a.lengthMinutes ?? 0);
      }
      return a.title.localeCompare(b.title);
    });
    return sortReversed ? sorted.reverse() : sorted;
  }, [audibleAccountFilter, audibleAccountLabels, groupedLibationBooks, searchQuery, sortMode, sortReversed, librarySource, purchaseAccountFilter]);
  const audibleProfiles = useMemo(() => {
    const profiles = new Map<string, string>();
    for (const book of libationBooks) {
      profiles.set(book.profileId, audibleAccountLabels.get(book.profileId) ?? book.profileName);
    }
    return [...profiles].map(([id, name]) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name));
  }, [audibleAccountLabels, libationBooks]);

  const allAudibleAccounts = useMemo(() => {
    const accounts = new Map(audibleProfiles.map(account => [account.id, account.name]));
    for (const account of libationStatus?.accounts ?? []) accounts.set(account.id, account.name || account.accountId);
    return [...accounts].map(([id, name]) => ({ id, name }));
  }, [audibleProfiles, libationStatus]);
  useEffect(() => {
    if (purchaseAccountFilter.startsWith("libro:") && libroAccounts && !libroAccounts.some(account => `libro:${account.email}` === purchaseAccountFilter)) setPurchaseAccountFilter("all");
    if (purchaseAccountFilter.startsWith("audible:") && libationStatus && !allAudibleAccounts.some(account => `audible:${account.id}` === purchaseAccountFilter)) setPurchaseAccountFilter("all");
  }, [purchaseAccountFilter, libroAccounts, libationStatus, allAudibleAccounts]);

  // Accounts come and go in Libation, so a filter pinned to a departed account
  // would quietly show an empty library under a select that reads "All accounts".
  useEffect(() => {
    if (audibleAccountFilter === "all") return;
    const known = (libationStatus?.accounts ?? []).some((account) => account.id === audibleAccountFilter)
      || audibleProfiles.some((profile) => profile.id === audibleAccountFilter);
    if (!known && (libationStatus || audibleProfiles.length > 0)) {
      setAudibleAccountFilter("all");
    }
  }, [audibleAccountFilter, audibleProfiles, libationStatus]);

  const loadLibationStatus = useCallback(async () => {
    const generation = libationAccountGenerationRef.current;
    if (!capabilities.imports || (!currentUser.isAdmin && !native)) {
      setLibationStatus(null);
      setLibationStatusError(null);
      return false;
    }
    try {
      if (currentUser.isAdmin) {
        const status = await getLibationStatus();
        if (generation !== libationAccountGenerationRef.current) return false;
        setLibationStatus(status);
      } else {
        const access = await getLibationAccess();
        if (generation !== libationAccountGenerationRef.current) return false;
        setLibationStatus({
          enabled: access.enabled,
          cliPath: null,
          libationFilesDir: null,
          libraryRoot: "",
          accounts: [],
          authenticated: access.enabled,
          message: access.enabled ? null : "Libation is not configured on this server.",
          autoRefreshHours: access.autoRefreshHours,
          manualRefreshesPerHour: access.manualRefreshesPerHour
        });
      }
      setLibationStatusError(null);
      return true;
    } catch (error) {
      if (generation !== libationAccountGenerationRef.current) return false;
      setLibationStatusError(errorMessage(error, "The Audible connection status could not be checked."));
      return false;
    }
  }, [capabilities.imports, currentUser.isAdmin, native]);

  const loadLibationBooks = useCallback(async (clearError = true) => {
    const generation = ++libationCatalogGenerationRef.current;
    setLibationLoading(true);
    if (clearError) {
      setLibationError(null);
    }
    try {
      const nextBooks = await getLibationBooks();
      if (generation !== libationCatalogGenerationRef.current) return;
      setLibationBooks(nextBooks);
      const confirmedAsins = new Set(nextBooks.filter((book) => !!book.localBookId).map((book) => book.catalogId));
      setLibationFinalizingAsins((current) => {
        const next = new Set([...current].filter((asin) => !confirmedAsins.has(asin)));
        return next.size === current.size ? current : next;
      });
      setLibationBooksLoaded(true);
      await loadLibationStatus();
    } catch {
      if (generation !== libationCatalogGenerationRef.current) return;
      setLibationError("Libation books could not be loaded.");
      setLibationBooksLoaded(true);
    } finally {
      if (generation === libationCatalogGenerationRef.current) setLibationLoading(false);
    }
  }, [loadLibationStatus, setLibationBooks, setLibationBooksLoaded]);

  function applyLibationAccountChange(profileId: string, status: LibationStatus | void) {
    // Keep the cached catalog correct even if the reload fails or an older
    // listing finishes after this account was changed.
    libationCatalogGenerationRef.current += 1;
    libationAccountGenerationRef.current += 1;
    if (status) {
      setLibationStatus(status);
      setLibationStatusError(null);
    }
    else setLibationStatus(current => current ? {
      ...current,
      accounts: current.accounts.filter(account => account.id !== profileId),
      autoImportAccountIds: current.autoImportAccountIds?.filter(id => id !== profileId)
    } : current);
    const account = status?.accounts.find(account => account.id === profileId);
    setLibationBooks(current => status
      ? current.map(book => book.profileId === profileId && account ? { ...book, profileName: account.name || account.accountId } : book)
      : current.filter(book => book.profileId !== profileId));
    if (!status) {
      const belongsToAccount = (id: string) => id.startsWith(`${profileId}:`);
      setLibationFinalizingAsins(current => new Set([...current].filter(id => !belongsToAccount(id))));
      setLibationFinalizationFailures(current => new Set([...current].filter(id => !belongsToAccount(id))));
      for (const id of libationFinalizationStartedRef.current.keys()) {
        if (belongsToAccount(id)) libationFinalizationStartedRef.current.delete(id);
      }
    }
    setLibationLoading(false);
    setLibationBooksLoaded(false);
  }

  useEffect(() => {
    if (currentUser.isAdmin || native) {
      void loadLibationStatus();
    }
  }, [currentUser.isAdmin, loadLibationStatus, native]);

  useEffect(() => {
    if (!currentUser.isAdmin || !isOperaLibre) {
      return;
    }
    const timer = window.setInterval(() => {
      if (!document.hidden) void loadLibationStatus();
    }, 60_000);
    return () => window.clearInterval(timer);
  }, [currentUser.isAdmin, isOperaLibre, loadLibationStatus]);

  useEffect(() => {
    if (!capabilities.administration) return;
    let cancelled = false;
    const generation = libationJobsGenerationRef.current;
    void listJobs()
      .then((jobs) => {
        if (cancelled || generation !== libationJobsGenerationRef.current) {
          return;
        }
        const next = reconcileLibationJobs(jobs, libationJobsRef.current);
        libationJobsRef.current = next;
        setLibationJobs(next);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [capabilities.administration]);

  useEffect(() => {
    if (!currentUser.isAdmin || !isOperaLibre || demoMode || localMode) return;
    if (!libationStatus?.autoImportAccountIds?.length && librarySource !== "audible" && librarySource !== "all") return;
    let cancelled = false;
    const refreshJobs = async () => {
      if (document.hidden || libationJobsRef.current.some(isPendingJob)) return;
      try {
        const generation = libationJobsGenerationRef.current;
        const jobs = await listJobs();
        if (cancelled || generation !== libationJobsGenerationRef.current) return;
        const previous = libationJobsRef.current;
        const next = reconcileLibationJobs(jobs, previous);
        const finished = next.filter(job => !isPendingJob(job) && !previous.some(prior => prior.id === job.id && !isPendingJob(prior)));
        libationJobsRef.current = next;
        setLibationJobs(next);
        if (finished.length) {
          void loadBooks();
          void loadLibationBooks(false);
        }
      } catch { /* The next visible poll retries. */ }
    };
    const timer = window.setInterval(() => void refreshJobs(), 15_000);
    document.addEventListener("visibilitychange", refreshJobs);
    return () => { cancelled = true; window.clearInterval(timer); document.removeEventListener("visibilitychange", refreshJobs); };
  }, [currentUser.isAdmin, demoMode, isOperaLibre, localMode, librarySource, libationStatus?.autoImportAccountIds?.length, loadBooks, loadLibationBooks]);

  useEffect(() => {
    if ((librarySource === "audible" || librarySource === "all") && libationStatus?.enabled && !libationBooksLoaded && !libationLoading) {
      void loadLibationBooks();
    }
  }, [libationBooksLoaded, libationLoading, libationStatus?.enabled, librarySource, loadLibationBooks]);

  // Effects read the current catalog without restarting after a fetch.
  const libationBooksRef = useRef(libationBooks);
  libationBooksRef.current = libationBooks;

  useEffect(() => {
    if (
      !capabilities.imports ||
      (librarySource !== "audible" && librarySource !== "all") ||
      currentUser.libationAccess !== "approval"
    ) {
      return;
    }
    let cancelled = false;
    let requestInFlight = false;
    const catalogIdFor = (request: LibationDownloadRequest) =>
      request.catalogId ??
      (request.profileId
        ? `${request.profileId}:${request.asin}`
        : libationBooksRef.current.find((book) => book.asin === request.asin)?.catalogId ?? `legacy:${request.asin}`);
    const refreshRequests = () => {
      if (requestInFlight) return;
      requestInFlight = true;
      void listLibationRequests()
        .then((requests) => {
          if (cancelled) return;
          const ownRequests = requests.filter((request) => request.userId === currentUser.id);
          const prior = libationDownloadRequestsRef.current;
          const completedIds = new Set(prior.filter((request) => request.status === "completed").map((request) => request.id));
          const newlyCompletedAsins = libationRequestsLoadedRef.current
            ? ownRequests
                .filter(
                  (request) =>
                    request.status === "completed" &&
                    !completedIds.has(request.id)
                )
                .map(catalogIdFor)
            : [];
          libationDownloadRequestsRef.current = ownRequests;
          libationRequestsLoadedRef.current = true;
          setLibationDownloadRequests(ownRequests);
          const approvedAsins = ownRequests
            .filter((request) => request.status === "approved" && request.jobId)
            .map(catalogIdFor);
          const activeAsins = [...approvedAsins, ...newlyCompletedAsins];
          // Keep the download confirmation running when no new titles arrive.
          setLibationFinalizingAsins((current) =>
            activeAsins.every((asin) => current.has(asin)) ? current : new Set([...current, ...activeAsins])
          );
        })
        .catch(() => undefined)
        .finally(() => { requestInFlight = false; });
    };
    // Poll quickly only while a request is still moving (awaiting a decision
    // or approved and downloading); otherwise a slow check still notices a
    // new decision. A hidden page polls not at all and catches up on return.
    let lastRefreshAt = 0;
    const tick = (force = false) => {
      if (document.visibilityState === "hidden") return;
      const moving = libationDownloadRequestsRef.current.some(
        (request) => request.status === "pending" || request.status === "approved"
      );
      const now = Date.now();
      if (!force && !moving && now - lastRefreshAt < 60_000) return;
      lastRefreshAt = now;
      refreshRequests();
    };
    const onVisible = () => tick(true);
    tick(true);
    const timer = window.setInterval(() => tick(), 5000);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [capabilities.imports, currentUser.id, currentUser.libationAccess, librarySource]);

  // Keyed on whether anything is pending, not on the job list itself: each
  // poll replaces the list, which would otherwise rebuild the timer on every
  // tick. The callback reads jobs and books through refs so it stays current.
  const libationJobsPending = libationJobs.some(isPendingJob);
  useEffect(() => {
    if (!libationJobsPending) {
      return;
    }

    let cancelled = false;
    let requestInFlight = false;
    const timer = window.setInterval(() => {
      if (document.hidden || requestInFlight) {
        return;
      }
      requestInFlight = true;
      const generation = libationJobsGenerationRef.current;
      const previous = libationJobsRef.current;
      const jobsRequest = currentUser.isAdmin
        ? listJobs()
        : Promise.all(previous.filter(isPendingJob).map((job) => getJob(job.id))).then((updates) => {
            const updatesById = new Map(updates.map((job) => [job.id, job]));
            return previous.map((job) => updatesById.get(job.id) ?? job);
          });
      void jobsRequest
        .then((jobs) => {
          if (cancelled || generation !== libationJobsGenerationRef.current) {
            return;
          }
          const next = reconcileLibationJobs(jobs, previous);
          const nextById = new Map<string, { current: JobStatus; finished: boolean | undefined }>();
          for (const current of next) {
            nextById.set(current.id, { current, finished: undefined });
          }
          const finishedJobs: JobStatus[] = [];
          for (const prior of previous) {
            const item = nextById.get(prior.id);
            if (!item) continue;
            // For repeated IDs, compare the first prior status with the last current one.
            item.finished ??= isPendingJob(prior) && !isPendingJob(item.current);
            if (item.finished) finishedJobs.push(item.current);
          }
          libationJobsRef.current = next;
          setLibationJobs(next);
          if (finishedJobs.length > 0) {
            const completedAsins = finishedJobs.flatMap((job) => {
              if (job.status !== "completed") {
                return [];
              }
              if (job.kind === "libation-liberate" && job.targetId) {
                return [job.targetId];
              }
              if (job.kind === "libation-liberate-all") {
                return libationBooksRef.current.filter((book) => !book.localBookId).map((book) => book.catalogId);
              }
              return [];
            });
            if (completedAsins.length > 0) {
              const now = Date.now();
              for (const asin of completedAsins) {
                libationFinalizationStartedRef.current.set(asin, now);
              }
              setLibationFinalizingAsins((current) => new Set([...current, ...completedAsins]));
            }
            void loadBooks();
            if (!next.some(isPendingJob)) {
              void loadLibationBooks(false);
            }
            const failedJob = finishedJobs.find((job) => job.status === "failed");
            if (failedJob) {
              setLibationError(jobSummary(failedJob));
            }
          }
        })
        .catch(() => undefined)
        .finally(() => {
          requestInFlight = false;
        });
    }, 1200);

    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [currentUser.isAdmin, libationJobsPending, loadBooks, loadLibationBooks]);

  useEffect(() => {
    if (libationJobs.some(isPendingJob)) {
      return;
    }
    const remainingAsins = new Set(
      [...libationFinalizingAsins].filter(
        (asin) =>
          !libationFinalizationFailures.has(asin) &&
          !libationBooks.some((book) => book.catalogId === asin && !!book.localBookId)
      )
    );
    if (remainingAsins.size === 0) {
      return;
    }
    for (const asin of remainingAsins) {
      if (!libationFinalizationStartedRef.current.has(asin)) {
        libationFinalizationStartedRef.current.set(asin, Date.now());
      }
    }

    let cancelled = false;
    let checking = false;
    let timer: number | null = null;
    const pollStartedAt = Date.now();
    const scheduleNext = () => {
      if (cancelled || remainingAsins.size === 0 || document.hidden) return;
      const elapsed = Date.now() - pollStartedAt;
      const delay = elapsed < 30_000 ? 4_000 : 10_000;
      timer = window.setTimeout(() => void confirmDownloads(), delay);
    };
    const confirmDownloads = async () => {
      if (cancelled || document.hidden || checking || remainingAsins.size === 0) {
        return;
      }
      checking = true;
      try {
        const generation = libationCatalogGenerationRef.current;
        const nextBooks = await getLibationBooks();
        if (cancelled || generation !== libationCatalogGenerationRef.current) {
          return;
        }
        setLibationBooks(nextBooks);
        setLibationBooksLoaded(true);

        const now = Date.now();
        const failedAsins: string[] = [];
        let confirmedDownload = false;
        for (const asin of remainingAsins) {
          const localBook = nextBooks.find((book) => book.catalogId === asin && !!book.localBookId);
          if (localBook) {
            confirmedDownload = true;
            remainingAsins.delete(asin);
            libationFinalizationStartedRef.current.delete(asin);
            setLibationFinalizingAsins((current) => {
              const next = new Set(current);
              next.delete(asin);
              return next;
            });
            continue;
          }
          const startedAt = libationFinalizationStartedRef.current.get(asin) ?? now;
          const timeout = currentUser.isAdmin
            ? LIBATION_CONFIRM_TIMEOUT_MS
            : LIBATION_READER_DOWNLOAD_TIMEOUT_MS;
          if (now - startedAt >= timeout) {
            failedAsins.push(asin);
            remainingAsins.delete(asin);
            libationFinalizationStartedRef.current.delete(asin);
          }
        }

        if (confirmedDownload) {
          window.setTimeout(() => void loadBooks(), 250);
        }

        if (failedAsins.length > 0) {
          setLibationFinalizingAsins((current) => {
            const next = new Set(current);
            for (const asin of failedAsins) {
              next.delete(asin);
            }
            return next;
          });
          setLibationFinalizationFailures((current) => new Set([...current, ...failedAsins]));
          const failedTitle = libationBooks.find((book) => book.asin === failedAsins[0])?.title;
          setLibationError(
            `${failedTitle ?? "The title"} never appeared in your library. Decryption or import may have failed.`
          );
        }
      } catch {
        // Keep the title in Adding while the server is temporarily unreachable;
        // a connection failure is not evidence that decryption failed.
      } finally {
        checking = false;
        scheduleNext();
      }
    };
    const onVisibilityChange = () => {
      if (!document.hidden && remainingAsins.size > 0) {
        if (timer !== null) {
          window.clearTimeout(timer);
          timer = null;
        }
        void confirmDownloads();
      }
    };

    void confirmDownloads();
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      cancelled = true;
      document.removeEventListener("visibilitychange", onVisibilityChange);
      if (timer !== null) {
        window.clearTimeout(timer);
      }
    };
    // libationBooks is read once, when the check starts; the check then fetches
    // and stores fresh books itself, so listing it would restart the check
    // after every fetch it makes.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- libationBooks is read once when the check starts; listing it would restart the check after every fetch it makes
  }, [currentUser.isAdmin, libationFinalizationFailures, libationFinalizingAsins, libationJobs, loadBooks]);

  function trackLibationJob(job: JobStatus) {
    // Any jobs response already in flight may have been captured before this
    // POST reached the server. Invalidate it so it cannot erase the optimistic
    // job and stop the poller.
    libationJobsGenerationRef.current += 1;
    const next = [job, ...libationJobsRef.current.filter((existing) => existing.id !== job.id)];
    libationJobsRef.current = next;
    setLibationJobs(next);
  }

  async function startLibationSync() {
    setLibationError(null);
    setLibationRefreshPending(true);
    try {
      const created = await syncLibationLibrary();
      trackLibationJob({
        id: created.jobId,
        kind: "libation-sync",
        targetId: null,
        status: "queued",
        startedAt: new Date().toISOString(),
        finishedAt: null,
        exitCode: null,
        output: "Checking Audible for new purchases.",
        error: null
      });
    } catch (error) {
      setLibationError(errorMessage(error, "The Audible library refresh could not be started."));
    } finally {
      setLibationRefreshPending(false);
    }
  }

  // Refreshing Get books asks Libation to check Audible rather than reread its
  // last scan; the list reloads when that job finishes.
  async function refreshAudiblePurchases() {
    if (canCheckAudible(libationStatus, libationRefreshPending || !!refreshLibationJob)) {
      await startLibationSync();
    } else {
      await loadLibationBooks();
    }
  }

  async function startLiberation(book: LibationBook) {
    setLibationError(null);
    libationFinalizationStartedRef.current.delete(book.catalogId);
    setLibationFinalizingAsins((current) => {
      const next = new Set(current);
      next.delete(book.catalogId);
      return next;
    });
    setLibationFinalizationFailures((current) => {
      const next = new Set(current);
      next.delete(book.catalogId);
      return next;
    });
    setLibationRequests((current) => new Set(current).add(book.catalogId));
    try {
      let actingUser = currentUser;
      if (isOperaLibre && !demoMode && !localMode) {
        try {
          actingUser = await getMe();
          onCurrentUserChanged(actingUser);
        } catch {
          // Let the acquisition request surface a useful server or network
          // error if the account refresh is temporarily unavailable.
        }
      }
      if (actingUser.libationAccess === "approval") {
        const request = await requestLibationBook(book.asin, book.title, book.profileId);
        setLibationDownloadRequests((current) => {
          const next = [request, ...current.filter((item) => item.id !== request.id)];
          libationDownloadRequestsRef.current = next;
          libationRequestsLoadedRef.current = true;
          return next;
        });
        return;
      }
      const created = await liberateLibationBook(book.profileId, book.asin);
      if (actingUser.isAdmin) {
        trackLibationJob({
          id: created.jobId,
          kind: "libation-liberate",
          targetId: book.catalogId,
          status: "queued",
          startedAt: new Date().toISOString(),
          finishedAt: null,
          exitCode: null,
          output: `Starting liberation for ${book.title}.`,
          error: null
        });
      } else {
        libationFinalizationStartedRef.current.set(book.catalogId, Date.now());
        setLibationFinalizingAsins((current) => new Set([...current, book.catalogId]));
      }
    } catch (error) {
      setLibationError(errorMessage(error, `The download could not be started for ${book.title}.`));
    } finally {
      setLibationRequests((current) => {
        const next = new Set(current);
        next.delete(book.catalogId);
        return next;
      });
    }
  }

  async function startAllLiberation() {
    setLibationError(null);
    setLibationAllPending(true);
    try {
      const created = await liberateAllLibationBooks();
      trackLibationJob({
        id: created.jobId,
        kind: "libation-liberate-all",
        targetId: null,
        status: "queued",
        startedAt: new Date().toISOString(),
        finishedAt: null,
        exitCode: null,
        output: "Starting Audible library sync and download for all books.",
        error: null
      });
    } catch (error) {
      setLibationError(errorMessage(error, "Libation download-all could not be started."));
    } finally {
      setLibationAllPending(false);
    }
  }

  return {
    allAudibleAccounts,
    audibleAccountFilter,
    audibleAccountLabels,
    brokenLibationAccounts,
    canBrowseLibation,
    displayedLibationJobs,
    downloadAllLibationJob,
    isRefreshingAudible,
    libationAllPending,
    libationBooks,
    libationBooksLoaded,
    libationDownloadRequests,
    libationError: libationError ?? libationStatusError,
    libationFinalizationFailures,
    libationFinalizingAsins,
    libationJobs,
    libationLoading,
    libationMessage,
    libationRefreshPending,
    libationRequests,
    libationStatus,
    libroAccounts,
    libroAvailable,
    libroOnDevice,
    libroRefreshKey,
    loadLibationBooks,
    loadLibationStatus,
    applyLibationAccountChange,
    setLibationStatus: (status: LibationStatus) => {
      libationAccountGenerationRef.current += 1;
      setLibationStatus(status);
      setLibationStatusError(null);
    },
    pendingLibationJobs,
    purchaseAccountFilter,
    refreshAudiblePurchases,
    refreshLibationJob,
    setAudibleAccountFilter,
    setLibationBooks,
    setLibationBooksLoaded,
    setLibroAccounts,
    setLibroDestination,
    setLibroRefreshKey,
    setPurchaseAccountFilter,
    showAudiblePurchases,
    startAllLiberation,
    startLibationSync,
    startLiberation,
    visibleLibationBooks,
    audibleBookCount: groupedLibationBooks.length
  };
}
