import { ChevronRight } from "lucide-react";

/** A store's heading in Get books, with the way to its Settings beside it. */
export function StoreHeading({ store, connected, onOpenSettings }: { store: string; connected: boolean; onOpenSettings?: () => void; }) {
  return <>
    <div><h2>{store}</h2>{!connected ? <p>Connect your account in Settings to browse your purchases.</p> : null}</div>
    {onOpenSettings ? <button type="button" className="purchase-settings-link" aria-label={connected ? `${store} accounts & settings` : "Open Settings"} onClick={onOpenSettings}>{connected ? "Accounts & settings" : "Open Settings"} <ChevronRight size={14} /></button> : null}
  </>;
}
