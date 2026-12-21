// No imports, so `node --test` runs its test without a bundler.

/**
 * Found for one try: the Releases its table lists. A second Decide with no new search shares the try, so the first
 * choose step can count fewer. With judged Releases dropped by retention, the step's count stands, then the sightings.
 */
export function foundCount(listed: number, counted: number | undefined, sighted: number): number {
  return listed || counted || sighted;
}
