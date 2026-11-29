import {
  Gamepad2,
  Headphones,
  Library,
  ScrollText,
  Settings
} from "lucide-react";
import type { NativeTab } from "./nativeTabs";

export function SpineTabBar({
  shownTab,
  nativeTab,
  isAdmin,
  brokenLibationAccountCount,
  gamesEnabled,
  showLedgerTab,
  onOpenNativeTab
}: {
  shownTab: NativeTab;
  nativeTab: NativeTab;
  isAdmin: boolean;
  brokenLibationAccountCount: number;
  gamesEnabled: boolean;
  showLedgerTab: boolean;
  onOpenNativeTab: (tab: NativeTab) => void;
}) {
  return (
    <nav className="spine-tabs" aria-label="Primary">
      <button
        type="button"
        className={`spine-tab ${shownTab === "shelf" ? "active" : ""}`}
        aria-current={shownTab === "shelf" ? "page" : undefined}
        onClick={() => onOpenNativeTab("shelf")}
      >
        <Library size={20} strokeWidth={1.6} />
        <span>Shelf</span>
        {isAdmin && brokenLibationAccountCount > 0 ? <em className="nav-alert-badge">{brokenLibationAccountCount}</em> : null}
      </button>
      <button
        type="button"
        className={`spine-tab ${shownTab === "reading" ? "active" : ""}`}
        aria-current={shownTab === "reading" ? "page" : undefined}
        onClick={() => onOpenNativeTab("reading")}
      >
        <Headphones size={20} strokeWidth={1.6} />
        <span>Listening</span>
      </button>
      {gamesEnabled ? (
        <button
          type="button"
          className={`spine-tab ${nativeTab === "games" ? "active" : ""}`}
          aria-current={nativeTab === "games" ? "page" : undefined}
          onClick={() => onOpenNativeTab("games")}
        >
          <Gamepad2 size={20} strokeWidth={1.6} />
          <span>Games</span>
        </button>
      ) : null}
      {showLedgerTab ? (
        <button
          type="button"
          className={`spine-tab ${nativeTab === "ledger" ? "active" : ""}`}
          aria-current={nativeTab === "ledger" ? "page" : undefined}
          onClick={() => onOpenNativeTab("ledger")}
        >
          <ScrollText size={20} strokeWidth={1.6} />
          <span>Ledger</span>
        </button>
      ) : null}
      <button
        type="button"
        className={`spine-tab ${(nativeTab === "settings" || nativeTab === "admin") ? "active" : ""}`}
        aria-current={(nativeTab === "settings" || nativeTab === "admin") ? "page" : undefined}
        onClick={() => onOpenNativeTab("settings")}
      >
        <Settings size={20} strokeWidth={1.6} />
        <span>Settings</span>
      </button>
    </nav>
  );
}
