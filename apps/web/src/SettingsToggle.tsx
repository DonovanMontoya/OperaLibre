import type { ReactNode } from "react";

export type ToggleControl = {
  enabled: boolean;
  onToggle: () => void;
};

type SettingsToggleProps = ToggleControl & {
  label: string;
  children: ReactNode;
  disabled?: boolean;
  ariaLabel?: string;
  nested?: boolean;
};

export function SettingsToggle({ label, enabled, onToggle, children, disabled, ariaLabel = label, nested }: SettingsToggleProps) {
  return (
    <div className={nested ? "settings-toggle-row settings-toggle-nested" : "settings-toggle-row"}>
      <span>
        <strong>{label}</strong>
        <small>{children}</small>
      </span>
      <button
        type="button"
        className="settings-switch"
        role="switch"
        aria-checked={enabled}
        aria-label={ariaLabel}
        disabled={disabled}
        onClick={onToggle}
      >
        <span aria-hidden="true" />
      </button>
    </div>
  );
}
