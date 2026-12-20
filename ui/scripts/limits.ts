// The limits every frontend test process runs under (#2101): `run.ts` applies them, `watchdog.ts` holds
// the resident cap and the grace past the timeout.

/** Set well above what a logic test needs. */
export const LIMITS = {
  /** V8's old space, per test process. */
  heapMb: 512,
  /** Resident memory, per test process, heap or not. */
  residentMb: 1024,
  /** One test, start to end. */
  testMs: 20_000,
  /** How much later the watchdog ends a test the timeout cannot reach. */
  graceMs: 5_000,
  /** Test files at once. */
  files: 4,
};

export const HEAP_FLAG = `--max-old-space-size=${LIMITS.heapMb}`;

export const COMMAND = "node scripts/run.ts scripts/<file>.test.ts";
