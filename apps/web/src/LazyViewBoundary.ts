import React, { type ReactNode } from "react";

type Props = { children?: ReactNode; reload?: () => void };
type State = { failed: boolean };

const reloadPage = () => window.location.reload();

/** Catches a lazy screen whose chunk failed to load. After a server update an
 * open tab asks for an old chunk name and gets a 404; without this boundary
 * React unmounts the whole app, audio element included, and playback stops.
 * Only the lazy screen is replaced. When nothing is playing or transferring,
 * the page reloads onto the new build by itself (staleBuild.ts); otherwise the
 * listener chooses when to reload. The notice stays until then: React keeps
 * the failed import, so the screens behind this boundary cannot open again
 * without a reload. Written without JSX so the unit tests can load it in plain
 * Node. */
export class LazyViewBoundary extends React.Component<Props, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  render() {
    if (!this.state.failed) return this.props.children ?? null;
    const reload = this.props.reload ?? reloadPage;
    return React.createElement(
      "div",
      { className: "lazy-view-error", role: "alert" },
      React.createElement("span", null, "This screen could not load. OperaLibre may have been updated."),
      React.createElement("button", { type: "button", onClick: () => reload() }, "Reload")
    );
  }
}

/** Keep a pending or unavailable feature isolated from the audio player. */
export function DeferredView({ children }: { children: ReactNode }) {
  return React.createElement(LazyViewBoundary, null,
    React.createElement(React.Suspense, { fallback: null }, children));
}
