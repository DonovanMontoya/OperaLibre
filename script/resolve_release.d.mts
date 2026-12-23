export type ReleaseChannel = "stable" | "nightly";
export type ReleaseAsset = { name: string; digest?: string; state?: string };
export type GitHubRelease = {
  tag_name: string;
  draft: boolean;
  prerelease: boolean;
  published_at: string;
  assets?: ReleaseAsset[];
};
export type ReleaseComparison = {
  status: string;
  files?: Array<{ filename: string; previous_filename?: string }>;
};
export type ReleaseOptions = {
  event?: string;
  channel: ReleaseChannel;
  branch?: string;
  sha?: string;
  tag?: string;
  stableTag?: string;
  date?: string;
  run?: string | number;
  sourceNightly?: string;
  sourceSha?: string;
};
export type ReleasePlan = {
  tag: string;
  ref: string;
  channel: ReleaseChannel;
  publish: boolean;
  tag_exists: boolean;
  stable_tag: string;
  nightly_needed: boolean;
};

export function resolveRelease(options: ReleaseOptions): string;
export function compareStableTags(left: string, right: string): number;
export function releasePlan(
  options: ReleaseOptions,
  api: (route: string) => unknown,
  paginate: (route: string) => unknown[]
): ReleasePlan;
export function changesNightly(comparison: ReleaseComparison): boolean;
export function nightlyFeedMatches(feed: GitHubRelease | undefined, release: GitHubRelease): boolean;
