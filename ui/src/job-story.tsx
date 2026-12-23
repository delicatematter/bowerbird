// A Job's step results as tables: each Release seen with why it was ruled out, the chosen one, then the steps after.
// Ids and Step names stay in `job_get` for agents.
import { Th } from "./columns";
import type { ReactNode } from "react";
import { Empty, QuotaSpent, ReleaseName, sameRelease, Waiting, When } from "./common";
import { ChoosingTable } from "./choosing";
import { foundCount } from "./found-count";
import { Comparisons, FileCompared } from "./comparison";
import { Help } from "./help";
import { MissedWords } from "./missed-words";
import { ReleaseTable } from "./release-table";
import { TableRow } from "./table-row";
import { TrackerNames, useNames } from "./tracker-names";
import { STATES } from "./states";
import type { Choosing, StepDetail, StepResult } from "./types";
import {
  DECIDED_BY_WORDS,
  countOf,
  listWords,
  pointsLabel,
  scoreParts,
  sizeLabel,
  stepWords,
  shownError,
} from "./words";

type Judged = Extract<StepDetail, { name: "judged" }>;
type Chosen = Extract<StepDetail, { name: "chosen" }>;
// The stored step keeps its old name.
type ChoosingStep = Extract<StepDetail, { name: "collecting" }>;
type MissedStep = Extract<StepDetail, { name: "missed" }>;

/** An open Job choosing, with its Want's Profile for the Level words. */
export type ChoosingStory = Choosing & { profileId: string | null };

/** One Release however many Trackers offered it: Decide judges each sighting alike. */
type Offered = { name: string; trackers: string[]; step: StepResult; judged: Judged };

/** A Search, its Decide, and what followed, up to the next Search after a give-up. */
type Attempt = { steps: StepResult[] };

/** Past this many rows, Found starts folded. */
const SEEN_OPEN = 12;

/** `held`: the Releases its Parts' files on disk came from. */
export function JobStory({ steps, choosing, held = [] }: { steps: StepResult[]; choosing?: ChoosingStory; held?: string[] }) {
  if (steps.length === 0) return <Empty title="No steps" />;
  const attempts = split(steps);
  return (
    <div className="story">
      {attempts.map((attempt, index) => (
        <section key={index} className="attempt">
          {attempts.length > 1 && (
            <h3 className="attempt-head">
              <span className="type-h2 tone-primary">Try {index + 1}</span>
              <span className="type-small tone-info">
                <When at={attempt.steps[0].happened_at} />
              </span>
            </h3>
          )}
          <AttemptStory steps={attempt.steps} held={held} choosing={index === attempts.length - 1 ? choosing : undefined} />
        </section>
      ))}
    </div>
  );
}

function split(steps: StepResult[]): Attempt[] {
  const attempts: Attempt[] = [];
  let current: StepResult[] = [];
  for (const step of steps) {
    const restarts = step.stage === "search" && current.some((s) => s.stage !== "search");
    if (restarts) {
      attempts.push({ steps: current });
      current = [];
    }
    current.push(step);
  }
  if (current.length > 0) attempts.push({ steps: current });
  return attempts;
}

function AttemptStory({ steps, choosing, held }: { steps: StepResult[]; choosing?: ChoosingStory; held: string[] }) {
  const offered = gather(steps);
  const chosenStep = steps.find((step) => step.detail?.name === "chosen");
  const chosen = chosenStep?.detail as Chosen | undefined;
  const choosingStep = steps.find((step) => step.detail?.name === "collecting")?.detail as ChoosingStep | undefined;
  const missed = steps.find((step) => step.detail?.name === "missed")?.detail as MissedStep | undefined;
  const picked = chosenStep && offered.find((o) => sameRelease(o.name, chosenStep.release_name));
  // Decide's own failures, then Fetch, Process and Place.
  const rest = steps.filter(
    (step) => step.detail == null || ["missed", "needs_help", "canceled", "file_compared", "not_placed"].includes(step.detail.name),
  );
  return (
    <>
      <Seen
        steps={steps}
        offered={offered}
        picked={picked}
        held={held}
        counted={chosen?.distinct || missed?.missed.releases}
      />
      {choosing ? (
        <>
          <h4>
            Choosing <span className="muted"><When at={choosing.choose_at} due /></span>
          </h4>
          <ChoosingTable choosing={choosing} profileId={choosing.profileId} />
        </>
      ) : (
        choosingStep && (
          <>
            <h4>Choosing</h4>
            <table className="stack">
              <thead>
                <TableRow rowStyle="head">
                  <Th tip="column.best">Best</Th>
                  <th className="num">Releases</th>
                  <Th tip="column.chooses">Chooses</Th>
                </TableRow>
              </thead>
              <tbody>
                <TableRow rowStyle="plain">
                  <td data-label="Best">
                    <ReleaseName name={choosingStep.best} />
                  </td>
                  <td data-label="Releases" className="num">
                    {choosingStep.releases}
                  </td>
                  <td data-label="Chooses"><When at={choosingStep.choose_at} due /></td>
                </TableRow>
              </tbody>
            </table>
          </>
        )
      )}
      {chosenStep?.release_name && chosen && (
        <>
          <h4>Chosen</h4>
          <div className="table-scroll">
            <table className="stack">
              <thead>
                <TableRow rowStyle="head">
                  <th>Release</th>
                  <th className="num">Size</th>
                  <Th tip="column.per_hour" className="num">Size per hour</Th>
                  <Th tip="column.score" className="num">Score</Th>
                  <th className="num">Seeders</th>
                  <Th tip="column.won_on">Why chosen</Th>
                </TableRow>
              </thead>
              <tbody>
                <TableRow rowStyle="plain">
                  <td data-label="Release" className="story-chosen">
                    <ReleaseName name={chosenStep.release_name} />
                  </td>
                  <td data-label="Size" className="num">{picked ? sizeWords(picked.judged) : "–"}</td>
                  <td data-label="Size per hour" className="num">{picked ? perHourWords(picked.judged) : "–"}</td>
                  <td data-label="Score" className="num">
                    {chosen.score ? pointsLabel(chosen.score.total) : "–"}
                    {chosen.score && chosen.score.parts.length > 0 && <div className="muted">{scoreParts(chosen.score)}</div>}
                  </td>
                  <td data-label="Seeders" className="num">{picked?.judged.seeders ?? "–"}</td>
                  <td data-label="Why chosen">{wonWords(chosen)}</td>
                </TableRow>
              </tbody>
            </table>
          </div>
        </>
      )}
      {rest.length > 0 && <Steps steps={rest} />}
    </>
  );
}

/** "the only Release that passed", or "higher score, best of 4 that passed". A retired word an older build stored (#2682) draws raw. */
function wonWords(chosen: Chosen): ReactNode {
  if (chosen.decided_by === "only") return "the only Release that passed";
  const largest = chosen.largest && chosen.decided_by === "size";
  const of = `, best of ${chosen.acceptable} that passed`;
  if (largest) return `largest${of}`;
  const word: string | undefined = DECIDED_BY_WORDS[chosen.decided_by];
  return word ? `${word}${of}` : <><code>{chosen.decided_by}</code>{of}</>;
}

/** The whole Release: the size per Part times the Parts it holds. */
const sizeWords = (judged: Judged) =>
  judged.size == null ? "–" : sizeLabel(judged.size * Math.max(judged.parts, 1));

/** Marked when the metadata gave no running time and one was assumed. */
const perHourWords = (judged: Judged) =>
  judged.per_hour == null ? "–" : `${judged.per_hour}${judged.running_assumed ? " (assumed)" : ""}`;

function Seen(props: { steps: StepResult[]; offered: Offered[]; picked?: Offered; held: string[]; counted?: number }) {
  const { steps, offered, picked, held, counted } = props;
  const names = useNames();
  const searched = steps.flatMap((step) => (step.detail?.name === "searched" ? [{ step, detail: step.detail }] : []));
  if (searched.length === 0 && offered.length === 0) return null;
  const ok = searched.filter(({ step }) => step.outcome === "ok");
  const total = foundCount(offered.length, counted, ok.reduce((sum, { detail }) => sum + detail.releases, 0));
  const feed = ok.some(({ detail }) => detail.feed);
  const failed = searched.filter(({ step }) => step.outcome !== "ok");
  const table = (
    <div className="table-scroll">
      <ReleaseTable
        quality={false}
        score={false}
        rows={offered.map((o) => {
          const rejects = o.judged.rules.filter((rule) => rule.verdict === "reject").map((rule) => rule.rule);
          return {
            name: o.name,
            tracker: <TrackerNames ids={o.trackers} />,
            sizeText: sizeWords(o.judged),
            seeders: o.judged.seeders,
            current: held.some((name) => sameRelease(name, o.name)),
            recommended: o === picked,
            out: o !== picked && o.step.outcome !== "accepted",
            fewSeeders: rejects.includes("min_seeders"),
            reason: o.judged.ruled_out_words,
            open: true,
            expansion: o.judged.compared?.length ? <Comparisons compared={o.judged.compared} /> : undefined,
          };
        })}
      />
    </div>
  );
  return (
    <>
      <h4>
        Found <span className="muted">{countOf(total, "Release")}{feed && " · Feed"}</span>
      </h4>
      {failed.map(({ step, detail }) => (
        <p key={detail.indexer_ids.join()} className="trouble">
          Search failed on {listWords(detail.indexer_ids.map(names.tracker))} · {shownError(step.reason)}
        </p>
      ))}
      {offered.length > SEEN_OPEN ? (
        <details>
          <summary>{offered.length} Releases</summary>
          {table}
        </details>
      ) : (
        offered.length > 0 && table
      )}
    </>
  );
}

function Steps({ steps }: { steps: StepResult[] }) {
  return (
    <>
      <h4>Steps</h4>
      <div className="table-scroll">
        <table className="story-steps stack">
          <tbody>
            {steps.map((step, index) => {
              const words = stepWords(step.step, step.stage);
              if (words == null || saidAgain(step, steps.slice(index + 1))) return null;
              return (
                <TableRow rowStyle="plain" key={index}>
                  <td className={`step-word${step.outcome === "ok" ? " tone-info" : step.outcome === "rejected" || step.outcome === "failed" ? " tone-error" : ""}`}>{step.detail?.name === "missed" ? STATES.missing.word : words}</td>
                  <td className={step.outcome === "ok" ? "tone-info" : undefined}>
                    <Outcome step={step} />
                  </td>
                  <td className={`when ${step.outcome === "ok" ? "tone-info" : "muted"}`}><When at={step.happened_at} /></td>
                </TableRow>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

function Outcome({ step }: { step: StepResult }) {
  if (step.detail?.name === "missed") return <MissedWords missed={step.detail.missed} />;
  if (step.detail?.name === "quota_spent") return <QuotaSpent resetsAt={step.detail.resets_at} />;
  if (step.detail?.name === "rate_limited") return <Waiting until={step.detail.until} />;
  if (step.detail?.name === "not_placed") {
    return (
      <>
        {step.reason}
        <Help details about={stepWords(step.step, step.stage) ?? step.step} text={step.detail.error} />
      </>
    );
  }
  if (step.detail?.name === "needs_help") {
    return (
      <>
        {step.reason}
        <details>
          <summary>{countOf(step.detail.release_names.length, "Release")}</summary>
          <ul>
            {step.detail.release_names.map((name, at) => (
              <li key={at}>
                <ReleaseName name={name} />
              </li>
            ))}
          </ul>
        </details>
      </>
    );
  }
  if (step.step === "refuse") {
    const compared = step.detail?.name === "file_compared" ? step.detail.compared : undefined;
    return (
      <>
        {step.release_name && <ReleaseName name={step.release_name} />} {compared ? <FileCompared compared={compared} line={step.reason} /> : shownError(step.reason)}
      </>
    );
  }
  return <>{shownError(step.reason)}</>;
}

/** A Step that refused the Release says why; the give-up after it says it once. */
const saidAgain = (step: StepResult, later: StepResult[]) =>
  step.outcome === "rejected" && later.some((next) => next.step === "refuse" && next.reason === step.reason);

function gather(steps: StepResult[]): Offered[] {
  const offered: Offered[] = [];
  for (const step of steps) {
    if (step.detail?.name !== "judged" || !step.release_name) continue;
    const known = offered.find((o) => sameRelease(o.name, step.release_name));
    if (known) {
      if (!known.trackers.includes(step.detail.indexer_id)) known.trackers.push(step.detail.indexer_id);
      // Seeders differ per Tracker, so one copy can pass where another failed: the passing one speaks.
      if (known.judged.ruled_out != null && step.detail.ruled_out == null) {
        known.step = step;
        known.judged = step.detail;
      }
      continue;
    }
    offered.push({ name: step.release_name, trackers: [step.detail.indexer_id], step, judged: step.detail });
  }
  return offered;
}
