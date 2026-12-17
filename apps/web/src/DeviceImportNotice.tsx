import { FolderOpen, LoaderCircle } from "lucide-react";
import type { DeviceNotice } from "./ConfirmDialogs";

export function DeviceImportButton({ busy, onImport }: { busy: boolean; onImport: () => Promise<void> }) {
  return (
    <button type="button" className="download-btn device-import-button" disabled={busy} onClick={() => void onImport()}>
      {busy ? <LoaderCircle size={17} className="spin-icon" /> : <FolderOpen size={17} />}
      {busy ? "Adding audiobook…" : "Choose audiobook files"}
    </button>
  );
}

export function DeviceImportNotice({ notice, busy, onRetry }: {
  notice: DeviceNotice | null;
  busy: boolean;
  onRetry: () => Promise<void>;
}) {
  if (notice?.source !== "deviceImport") return null;
  return <div className="empty-state error" role="alert">
    <span>{notice.message}</span>
    <button type="button" className="download-btn" disabled={busy} onClick={() => void onRetry()}>
      Try importing again
    </button>
  </div>;
}
