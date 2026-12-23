export const repositoryRoot: string;
/** Throws when VITE_API_BASE is set where the app must find its server another way. */
export function validateViteApiBase(options?: {
  command?: "serve" | "build";
  isPreview?: boolean;
  env?: Record<string, string | undefined>;
}): void;
export function devServerEnvironment(
  env?: Record<string, string | undefined>,
  cwd?: string
): Record<string, string | undefined>;
export function devProxyTarget(
  env?: Record<string, string | undefined>,
  cwd?: string
): string;
