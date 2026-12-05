import { ChevronDown, SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import { SettingsToggle, type ToggleControl } from "./SettingsToggle";

export function BehaviorSection({ children }: { children: ReactNode }) {
  return (
    <details className="behavior-settings">
      <summary>
        <span>
          <strong className="section-label"><SlidersHorizontal size={13} aria-hidden="true" /> Behavior</strong>
          <small>Playback, navigation, and reading preferences for this device</small>
        </span>
        <ChevronDown size={16} aria-hidden="true" />
      </summary>
      <div className="behavior-settings-body">{children}</div>
    </details>
  );
}

export function ContinueReadingSetting(props: ToggleControl) {
  return (
    <SettingsToggle label="Play when opening a book in progress" {...props}>
      Start playback when you tap a book you are partway through in Up Next. The play button always starts playback.
    </SettingsToggle>
  );
}

export function BookPreviewSetting(props: ToggleControl) {
  return (
    <SettingsToggle label="Audio previews" {...props}>
      Show a Preview bar beneath a book’s cover that plays its opening minutes.
    </SettingsToggle>
  );
}
