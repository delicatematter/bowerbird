/** How long a dialog shows that it is calculating, at the least: an answer sooner would make it flash. */
export const LEAST_WAIT_MS = 1000;

/** `work`'s answer or its error, no sooner than `LEAST_WAIT_MS` from now. */
export async function leastWait<T>(work: Promise<T>): Promise<T> {
  const waited = new Promise((done) => setTimeout(done, LEAST_WAIT_MS));
  try {
    return await work;
  } finally {
    await waited;
  }
}
