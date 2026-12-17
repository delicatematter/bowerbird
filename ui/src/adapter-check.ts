// Reading `adapter_check`'s problems: the source line each marks, and the fixture each is about.
import type { AdapterProblem } from "./types";

/** One check of an Adapter as a page shows it. */
export type CheckResult = { passes: boolean; total: number; problems: AdapterProblem[] };

/** The source line a problem names, `source:41:17` or `source:41`. */
export function sourceLine(problem: AdapterProblem): number | undefined {
  const line = /^source:(\d+)(?::\d+)?$/.exec(problem.at)?.[1];
  return line === undefined ? undefined : Number(line);
}

/**
 * Whether a fixture passed: unknown while a header or source problem kept the fixtures from running, and for one no
 * listed problem names while problems past the listed ones may.
 */
export function fixturePasses(result: CheckResult, name: string): boolean | undefined {
  if (!result.problems.every((problem) => problem.fixture != null)) return undefined;
  if (result.problems.some((problem) => problem.fixture === name)) return false;
  return result.total > result.problems.length ? undefined : true;
}
