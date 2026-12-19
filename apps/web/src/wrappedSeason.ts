import type { WrappedSummary } from "./wrappedModel";

/** At least a minute of listening before there is a year to talk about. */
export function hasYear(summary: WrappedSummary): boolean {
  return summary.totalSeconds >= 60 || summary.sessionCount > 0 || summary.finished.length > 0;
}

/**
 * The switch for Wrapped. When false, nothing of it shows: no launch
 * invitation, no Ledger card, whatever the date. Set it to false and ship an
 * update to take Wrapped away between seasons; set it back to true for the
 * next one.
 */
const WRAPPED_ENABLED = true;

/**
 * When Wrapped is on offer, as month-day pairs. It opens on `opens` and is
 * gone from `closes` on, which falls in the following year when it is
 * earlier in the calendar. Change these two to move the season; the launch
 * invitation and the Ledger card both follow them.
 */
export const WRAPPED_SEASON = { opens: { month: 12, day: 1 }, closes: { month: 1, day: 1 } };

/**
 * The year being wrapped if Wrapped is switched on and `now` falls inside the
 * season, otherwise null.
 */
export function wrappedSeasonYear(now: Date, season = WRAPPED_SEASON, enabled: boolean = WRAPPED_ENABLED): number | null {
  if (!enabled) return null;
  const wraps = season.closes.month < season.opens.month
    || (season.closes.month === season.opens.month && season.closes.day <= season.opens.day);
  for (const year of [now.getFullYear(), now.getFullYear() - 1]) {
    const opens = new Date(year, season.opens.month - 1, season.opens.day);
    const closes = new Date(year + (wraps ? 1 : 0), season.closes.month - 1, season.closes.day);
    if (now >= opens && now < closes) return year;
  }
  return null;
}

/** Where the launch invitation remembers it was answered, per server, account and year. */
export function wrappedInviteKey(serverKey: string, userId: string, year: number): string {
  return `operalibre.wrapped.invited.${serverKey}.${userId}.${year}`;
}
