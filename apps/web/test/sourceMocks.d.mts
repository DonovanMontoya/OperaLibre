/** Replace a src module's relative imports with inline module source text. */
export function mockSourceImports(file: string, mocks: Record<string, string>): void;
export function initialize(settings: { target: string; replacements: Record<string, string> }): void;
export function resolve(
  specifier: string,
  context: { parentURL?: string },
  nextResolve: (specifier: string, context: { parentURL?: string }) => unknown
): unknown;
