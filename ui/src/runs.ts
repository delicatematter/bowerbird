// No imports, so `node --test` runs its test without a bundler.

/**
 * Consecutive items with the same key, in order. Items without a key, and runs shorter than
 * `min`, stand alone.
 */
export function runsOf<T>(items: T[], keyOf: (item: T) => string | undefined, min: number): T[][] {
  const runs: T[][] = [];
  let run: T[] = [];
  let runKey: string | undefined;
  const flush = () => {
    if (run.length >= min) runs.push(run);
    else runs.push(...run.map((item) => [item]));
    run = [];
  };
  for (const item of items) {
    const key = keyOf(item);
    if (key === undefined || key !== runKey) flush();
    runKey = key;
    if (key === undefined) runs.push([item]);
    else run.push(item);
  }
  flush();
  return runs;
}
