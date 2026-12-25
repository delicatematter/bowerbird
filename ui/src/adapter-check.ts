// Reading `adapter_check`'s problems: the source line each marks.
import type { AdapterProblem } from "./types";

/** One check of an Adapter as a page shows it. */
export type CheckResult = { passes: boolean; total: number; problems: AdapterProblem[] };

/** The source line a problem names, `source:41:17` or `source:41`. */
export function sourceLine(problem: AdapterProblem): number | undefined {
  const line = /^source:(\d+)(?::\d+)?$/.exec(problem.at)?.[1];
  return line === undefined ? undefined : Number(line);
}
