// Why a chosen Release won, beside its name: its constant and count (#2750, #2755).
import { call } from "./api";
import { sameRelease, useLoad } from "./common";
import { Comparisons } from "./comparison";
import type { ChosenWhy, JobGetOutput, StepDetail } from "./types";
import { chosenReason } from "./words";

/** The line a `release_chosen` event carries; an event logged before #2755 has none. */
export function ChosenReason({ why }: { why: ChosenWhy }) {
  return <code className="chosen-why muted">{chosenReason(why)}</code>;
}

/** The line from the Job's chosen step, with the comparisons against a held file (4.54); nothing while it loads, or when the Job chose nothing. */
export function JobChosenWhy({ jobId }: { jobId: string }) {
  const loaded = useLoad(`chosen_why:${jobId}`, () => call<JobGetOutput>("job_get", { job_id: jobId }), false);
  if (loaded.status !== "ready") return null;
  const { steps } = loaded.value;
  const chosen = steps.find((step) => step.detail?.name === "chosen");
  if (!chosen?.detail || chosen.detail.name !== "chosen") return null;
  const judged = steps.find(
    (step): step is typeof step & { detail: Extract<StepDetail, { name: "judged" }> } =>
      step.detail?.name === "judged" && sameRelease(step.release_name ?? "", chosen.release_name),
  );
  return (
    <>
      <ChosenReason why={chosen.detail} />
      <Comparisons compared={judged?.detail.compared ?? []} />
    </>
  );
}
