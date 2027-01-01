export type VersionFile = "server" | "serverLock" | "blood" | "launcher" | "launcherLock" | "android" | "ios";
export type VersionField =
  | "server" | "serverLock" | "bloodVersion" | "bloodMark" | "launcher" | "launcherLock"
  | "androidName" | "androidCode" | "iosVersion" | "iosBuild";
/** Read from the files as text; a build change stores whole numbers. */
export type VersionFields = Record<VersionField, string | number>;
export type VersionChanges = Partial<Record<VersionField, string | number>>;

export const LINES: { server: VersionField[]; app: VersionField[] };
export function parseVersion(version: string): number[];
export function androidVersionCode(version: string, build: number): number;
export function readFields(texts: Record<VersionFile, string>): Record<VersionField, string>;
export function versionProblems(fields: VersionFields): string[];
export function setServer(fields: VersionFields, version: string): VersionChanges;
export function setApp(fields: VersionFields, version: string): VersionChanges;
export function bumpBuild(fields: VersionFields, requested?: string | number): VersionChanges;
export function writeFields(texts: Record<VersionFile, string>, changes: VersionChanges): Record<VersionFile, string>;
