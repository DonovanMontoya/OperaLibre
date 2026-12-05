import { ChevronDown, FlaskConical } from "lucide-react";
import { SettingsToggle, type ToggleControl } from "./SettingsToggle";

export function BetaFeaturesSettings(props: ToggleControl) {
  return (
    <details className="behavior-settings">
      <summary>
        <span><strong className="section-label"><FlaskConical size={13} aria-hidden="true" /> Beta Features</strong><small>Optional features to try</small></span>
        <ChevronDown size={16} aria-hidden="true" />
      </summary>
      <div className="behavior-settings-body">
        <SettingsToggle label="Audio clips" {...props}>
          Save and share private passages. Off by default; remembered on this device. Turning it off keeps saved clips.
        </SettingsToggle>
      </div>
    </details>
  );
}
