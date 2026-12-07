import { SettingsToggle } from "./SettingsToggle";
import { Users } from "lucide-react";
import { useState } from "react";
import { updateProgressSharing } from "./api";
import { errorMessage } from "./formatting";
import {
  isAnnouncingFinishes,
  isNotifiedOfFinishes,
  isSharingProgress,
  supportsFinishFeed
} from "./sharingSettings";
import type { AuthUser } from "./types";

type ProgressSharingCardProps = {
  user: AuthUser;
  onUserChanged: (user: AuthUser) => void;
  /** Sharing is reciprocal, so the library must be refetched after a change. */
  onSharingChanged: () => void;
};

export function ProgressSharingCard({
  user,
  onUserChanged,
  onSharingChanged
}: ProgressSharingCardProps) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const enabled = isSharingProgress(user);
  const announcing = isAnnouncingFinishes(user);
  const notified = isNotifiedOfFinishes(user);

  async function save(
    shareProgress: boolean,
    finishes: { announceFinishes: boolean; notifyFinishes: boolean }
  ) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const updated = await updateProgressSharing(shareProgress, finishes);
      onUserChanged(updated);
      // Only the master switch changes what the library returns; the two finer
      // ones move the feed alone, so the shelf does not need refetching.
      if (shareProgress !== enabled) onSharingChanged();
    } catch (err) {
      setError(errorMessage(err, "Could not change progress sharing."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="settings-card sharing-settings">
      <span className="section-label"><Users size={13} /> Shared reading</span>
      <SettingsToggle
        disabled={busy}
        label="Share my reading activity"
        enabled={enabled}
        onToggle={() => void save(!enabled, { announceFinishes: announcing, notifyFinishes: notified })}
      >
        Other listeners on this server see which books you have finished, how you
        rated them, and how far you are through the rest. Turning this off also
        hides theirs from you.
      </SettingsToggle>

      {/* Both of these live inside sharing, so they are offered only once it is
          on rather than sitting there disabled with nothing to explain them —
          and only when the server can actually honour them. */}
      {enabled && supportsFinishFeed(user) ? (
        <>
          <SettingsToggle
            nested
            ariaLabel="Announce when I finish a book"
            disabled={busy}
            label="Announce when I finish"
            enabled={announcing}
            onToggle={() => void save(enabled, { announceFinishes: !announcing, notifyFinishes: notified })}
          >
            Adds “{user.username} finished …” to the shared feed. Your progress stays
            visible either way; this only controls the announcement.
          </SettingsToggle>

          <SettingsToggle
            nested
            ariaLabel="Notify me when others finish a book"
            disabled={busy}
            label="Notify me about others"
            enabled={notified}
            onToggle={() => void save(enabled, { announceFinishes: announcing, notifyFinishes: !notified })}
          >
            Tells you when someone else finishes a book. In the app it is a badge on the
            bell; on the phone it is also a banner while the app is open.
          </SettingsToggle>
        </>
      ) : null}

      {error ? <p className="settings-hint settings-error">{error}</p> : null}
    </section>
  );
}
