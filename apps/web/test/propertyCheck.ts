import fc from "fast-check";

// Property tests run on a fixed seed so a failure in CI is the same failure
// locally. Asynchronous properties await fc.assert themselves with this seed.
// To explore further, pass another seed here while working and put
// any counterexample it finds into the property's module as a named case.
export const SEED = 0x0b00c5;

export function check<Ts extends [unknown, ...unknown[]]>(
  property: fc.IProperty<Ts>,
  numRuns = 300
): void {
  fc.assert(property, { seed: SEED, numRuns });
}

export { fc };
