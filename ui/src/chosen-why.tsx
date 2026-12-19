// Why a chosen Release won, beside its name: the Job's `chosen` step as its constant and count (#2750).
import { call } from "./api";
import { sameRelease, useLoad } from "./common";
import { Comparisons } from "./comparison";
import type { JobGetOutput, StepDetail } from "./types";
import { chosenReason } from "./words";

/** The line from the Job's chosen step; nothing while it loads, or when the Job chose nothing. A held file keeps its comparisons (4.54). */
export function ChosenWhy({ jobId, compare }: { jobId: string; compare?: boolean }) {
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
      <code className="chosen-why muted">{chosenReason(chosen.detail)}</code>
      {compare && <Comparisons compared={judged?.detail.compared ?? []} />}
    </>
  );
}
