export function previousReleaseTag(
  tags: string[],
  options: { channel: "stable" | "nightly"; tag: string; stableTag?: string }
): string;
/** The tag, or the newest commit on HEAD that carries its tree, or "" when neither exists. */
export function changelogBase(tag: string, git: (args: string[]) => string): string;
