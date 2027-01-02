// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { joined } from "../src/job-steps.ts";
import type { StepResult } from "../src/types.ts";

/** Lower case is a judged Release, upper case any other step. */
const steps = (names: string) => [...names].map((step) => ({ step, detail: step === step.toLowerCase() ? { name: "judged" } : undefined })) as unknown as StepResult[];
const names = (all: StepResult[]) => all.map(({ step }) => step).join("");

test("the pages of a job join into its steps in order, over two searches", () => {
  const pages = ["SabCSF", "ScCSdF", "SCSeFG"].map(steps);
  assert.equal(names(pages.reduce(joined)), "SabcCSdeFG");
});
