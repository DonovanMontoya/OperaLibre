export function ExperimentSwitch({ label, checked, disabled, onChange }: { label: string; checked: boolean; disabled: boolean; onChange: () => void }) {
  return (
    <button type="button" className="experiment-switch" role="switch" aria-checked={checked} aria-label={label} disabled={disabled} onClick={onChange}>
      <span aria-hidden="true" />
    </button>
  );
}
