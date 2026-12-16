// Controls that test/audible-management.tsx and test/libro-management.tsx put
// on window for their specs. The release functions exist only while a held
// request is waiting.
interface FixtureCall { path: string; method: string; body: unknown }

interface Window {
  audibleCalls?: FixtureCall[];
  setAudibleFailure?: (kind: string, enabled: boolean) => void;
  holdAudibleCatalog?: () => void;
  holdAudibleJobs?: () => void;
  holdAudibleStatus?: () => void;
  releaseAudibleCatalog?: () => void;
  releaseAudibleJobs?: () => void;
  releaseAudibleStatus?: () => void;
  finishAudibleStart?: () => void;
  refreshAudibleCatalog?: () => Promise<void>;
  libroCalls?: FixtureCall[];
}
