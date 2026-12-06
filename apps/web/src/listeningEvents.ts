// The app's one listening-event reporter, wired to the server. Events are
// sent and forgotten: a failure never touches playback. An older server
// without the endpoint turns reporting off for the rest of the session.

import { postListeningEvent } from "./api";
import { isMissingRoute } from "./apiError";
import { createListeningEventReporter } from "./listeningEventsModel";

let enabled = false;

/** Reporting runs only against a connected OperaLibre server. */
export function setListeningEventsEnabled(value: boolean) {
  enabled = value;
}

export const listeningEvents = createListeningEventReporter({
  send(bookId, event, keepalive) {
    if (!enabled) return;
    void postListeningEvent(bookId, event, keepalive).catch((error: unknown) => {
      if (isMissingRoute(error)) enabled = false;
    });
  },
  now: () => Date.now(),
  setTimer: (run, ms) => window.setTimeout(run, ms),
  clearTimer: (timer) => window.clearTimeout(timer as number)
});
