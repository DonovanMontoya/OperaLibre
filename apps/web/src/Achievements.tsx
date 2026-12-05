import { BookOpen, Check, Compass, Flame, Users } from "lucide-react";
import { useMemo, useState } from "react";
import { readingAchievements, readingRivalries } from "./readingAchievements";
import type { AuthUser, Book, ProfileStats } from "./types";
import { isSharingProgress } from "./sharingSettings";

export function Achievements({
  books,
  stats,
  user,
  onOpenBook,
  includeDeviceBooks = false,
  rivalriesAvailable = true
}: {
  books: Book[];
  stats: ProfileStats;
  user: AuthUser;
  onOpenBook: (id: string) => void;
  includeDeviceBooks?: boolean;
  rivalriesAvailable?: boolean;
}) {
  const [filter, setFilter] = useState("All");
  const achievements = useMemo(
    () => readingAchievements(books, stats, includeDeviceBooks),
    [books, includeDeviceBooks, stats]
  );
  const sharing = isSharingProgress(user);
  const rivalries = useMemo(
    () => readingRivalries(books, user.id, sharing && rivalriesAvailable),
    [books, rivalriesAvailable, user.id, sharing]
  );
  const earned = achievements.filter((item) => item.current >= item.target);
  const inProgress = achievements.filter((item) => item.current < item.target);
  const visible = filter === "Earned" ? earned
    : filter === "In progress" ? inProgress
    : [...earned, ...inProgress];
  return (
    <section
      className="ledger-achievements"
      aria-labelledby="achievements-heading"
    >
      <header className="achievements-heading">
        <div>
          <h2 id="achievements-heading">Achievements</h2>
          <p>Milestones from your reading activity.</p>
        </div>
        <div className="achievement-tally">
          <strong>
            {earned.length}
            <span> / {achievements.length}</span>
          </strong>
          <span>Earned</span>
        </div>
      </header>
      <div className="achievement-filters" aria-label="Filter achievements">
        {["All", "Earned", "In progress"].map((value) => (
          <button
            key={value}
            type="button"
            aria-pressed={filter === value}
            onClick={() => setFilter(value)}
          >
            {value}
          </button>
        ))}
      </div>
      {visible.length === 0 ? (
        <p className="achievement-note">
          Your collection starts with your next chapter. Explore All to find a
          milestone.
        </p>
      ) : null}
      <div className="achievement-grid">
        {visible.map((item) => {
          const unlocked = item.current >= item.target;
          const Icon =
            item.category === "Exploration"
              ? Compass
              : item.category === "Rituals"
                ? Flame
                : BookOpen;
          return (
            <article
              key={item.id}
              className={`achievement-card ${unlocked ? "is-earned" : ""}`}
            >
              <div className="achievement-card-top">
                <span className="achievement-seal" aria-hidden="true">
                  <Icon size={23} strokeWidth={1.4} />
                </span>
                <span className="achievement-state">
                  {item.category}
                </span>
              </div>
              <h3>{item.title}</h3>
              <p>{item.description}</p>
              <div className="achievement-progress">
                {unlocked ? (
                  <strong className="achievement-earned"><Check size={13} /> Earned</strong>
                ) : (
                  <>
                    {item.current > 0 || document.documentElement.classList.contains("platform-ios") ? (
                      <progress aria-label={item.title} max={item.target} value={item.current} />
                    ) : null}
                    <span>{Math.floor(item.current)} / {item.target} {item.target === 1 && item.unit === "books" ? "book" : item.unit}</span>
                  </>
                )}
              </div>
              {item.evidence ? (
                <button
                  className="achievement-evidence"
                  type="button"
                  onClick={() => onOpenBook(item.evidence!.bookId)}
                >
                  {item.evidence.label} <span aria-hidden="true">↗</span>
                </button>
              ) : null}
            </article>
          );
        })}
      </div>
      <p className="achievement-note">
        Based on your current accessible library and recorded activity.
        Marked-finished books count; metadata and reading-status changes can
        change your collection. Listening hours use measured time.
      </p>
      <section className="ledger-rivalries" aria-labelledby="rivalries-heading">
        <header>
          <Users size={19} />
          <h3 id="rivalries-heading">Reading together</h3>
          {rivalries.length > 0 ? <span>Live standings</span> : null}
        </header>
        {!rivalriesAvailable ? (
          <p className="achievement-note">
            Friendly standings return when the server reconnects.
          </p>
        ) : !sharing ? (
          <p className="achievement-note">
            Turn on “Share my reading activity” in Settings to discover fellow
            readers.
          </p>
        ) : rivalries.length === 0 ? (
          <p className="achievement-note">
            Start a book another sharing reader is reading to find your first
            friendly rivalry. Tied readers share the pace.
          </p>
        ) : (
          <ul>
            {rivalries.slice(0, 6).map((rivalry) => (
              <li key={rivalry.id}>
                <button
                  type="button"
                  onClick={() => onOpenBook(rivalry.bookId)}
                >
                  <span className="rivalry-symbol" aria-hidden="true">
                    {rivalry.leading ? "↗" : "→"}
                  </span>
                  <span>
                    <strong>{rivalry.title}</strong>
                    <span>{rivalry.detail}</span>
                  </span>
                  <BookOpen size={16} aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <p>
          Compare progress with readers who share their activity. Series standings
          count finished books in your library.
        </p>
      </section>
    </section>
  );
}
