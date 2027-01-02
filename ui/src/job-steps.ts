// A Job whole: `job_get` answers the Releases it judged in pages.
import { MAX_PAGE, call } from "./api.ts";
import type { JobGetOutput, StepResult } from "./types";

const isJudged = (step: StepResult | undefined) => step?.detail?.name === "judged";

/** The steps of two pages that follow each other, in order: each page holds its own judged ones and every other one. */
export function joined(first: StepResult[], next: StepResult[]): StepResult[] {
  const all: StepResult[] = [];
  let at = 0;
  for (const step of first) {
    if (!isJudged(step)) {
      while (isJudged(next[at])) all.push(next[at++]);
      at++;
    }
    all.push(step);
  }
  return [...all, ...next.slice(at)];
}

export async function wholeJob(job_id: string): Promise<JobGetOutput> {
  const read = (offset: number) => call<JobGetOutput>("job_get", { job_id, offset, limit: MAX_PAGE });
  let job = await read(0);
  while (job.next_offset !== null) {
    const next = await read(job.next_offset);
    job = { ...next, steps: joined(job.steps, next.steps) };
  }
  return job;
}
