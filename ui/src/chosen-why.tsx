// Why a chosen Release won, beside its name: in the words its History has.
import { call } from "./api";
import { sameRelease, useLoad } from "./common";
import { Comparisons } from "./comparison";
import type { ChosenWhy, JobGetOutput, StepDetail } from "./types";
import { chosenWords } from "./words";

/** The line a `release_chosen` event carries; an event logged by an older build has none. */
export function ChosenReason({ why }: { why: ChosenWhy }) {
  return <span className="muted">{chosenWords(why)}</span>;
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
