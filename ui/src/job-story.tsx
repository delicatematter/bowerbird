// A Job's step results as tables: each Release seen with why it was ruled out, the chosen one, then the steps after.
// Ids and Step names stay in `job_get` for agents.
import { Th } from "./columns";
import type { ReactNode } from "react";
import { Empty, ReleaseName, sameRelease, When } from "./common";
import { ChoosingTable } from "./choosing";
import { Comparisons, FileCompared } from "./comparison";
import { MissedWords } from "./missed-words";
import { TrackerNames, useNames } from "./tracker-names";
import type { Choosing, StepDetail, StepResult } from "./types";
import {
  DECIDED_BY_WORDS,
  WANT_STATE_LABEL,
  countOf,
  listWords,
  scoreParts,
  sizeLabel,
  stepWords,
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

/** Past this many rows, Seen starts folded. */
const SEEN_OPEN = 12;

export function JobStory({ steps, choosing }: { steps: StepResult[]; choosing?: ChoosingStory }) {
  if (steps.length === 0) return <Empty title="No steps" />;
  const attempts = split(steps);
  return (
    <div className="story">
      {attempts.map((attempt, index) => (
        <section key={index} className="attempt">
          {attempts.length > 1 && <h3>Try {index + 1}</h3>}
          <AttemptStory steps={attempt.steps} choosing={index === attempts.length - 1 ? choosing : undefined} />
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

function AttemptStory({ steps, choosing }: { steps: StepResult[]; choosing?: ChoosingStory }) {
  const offered = gather(steps);
  const chosenStep = steps.find((step) => step.detail?.name === "chosen");
  const chosen = chosenStep?.detail as Chosen | undefined;
  const choosingStep = steps.find((step) => step.detail?.name === "collecting")?.detail as ChoosingStep | undefined;
  const missed = steps.find((step) => step.detail?.name === "missed")?.detail as MissedStep | undefined;
  const picked = chosenStep && offered.find((o) => sameRelease(o.name, chosenStep.release_name));
  // Decide's own failures, then Fetch, Process and Place.
  const rest = steps.filter(
    (step) => step.detail == null || ["missed", "needs_help", "canceled", "file_compared"].includes(step.detail.name),
  );
  return (
    <>
      {/* Retention drops an old Job's judged Releases; its choose step still counts them. */}
      <Seen
        steps={steps}
        offered={offered}
        picked={picked}
        distinct={chosen?.distinct || missed?.missed.releases || offered.length}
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
            <table className="data stack">
              <thead>
                <tr>
                  <Th tip="column.best">Best</Th>
                  <Th tip="column.level">Level</Th>
                  <th>Releases</th>
                  <Th tip="column.chooses">Chooses</Th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td data-label="Best">
                    <ReleaseName name={choosingStep.best} />
                  </td>
                  <td data-label="Level">{choosingStep.level_name}</td>
                  <td data-label="Releases" className="num">
                    {choosingStep.releases}
                  </td>
                  <td data-label="Chooses"><When at={choosingStep.choose_at} due /></td>
                </tr>
              </tbody>
            </table>
          </>
        )
      )}
      {chosenStep?.release_name && chosen && (
        <>
          <h4>Chosen</h4>
          <div className="table-scroll">
            <table className="data stack">
              <thead>
                <tr>
                  <th>Release</th>
                  <th>Size</th>
                  <Th tip="column.per_hour">Per hour</Th>
                  <Th tip="column.level">Level</Th>
                  <Th tip="column.score">Score</Th>
                  <th>Seeders</th>
                  <Th tip="column.won_on">Won on</Th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td data-label="Release">
                    <ReleaseName name={chosenStep.release_name} />
                  </td>
                  <td data-label="Size" className="num">{picked ? sizeWords(picked.judged) : "–"}</td>
                  <td data-label="Per hour" className="num">{picked ? perHourWords(picked.judged) : "–"}</td>
                  <td data-label="Level">
                    Level {chosen.level} of {chosen.levels}
                    {chosen.largest ? ", largest" : chosen.on_target ? ", on target" : ", off target"}
                  </td>
                  <td data-label="Score" className="num">
                    {chosen.score ? chosen.score.total : "–"}
                    {chosen.score && chosen.score.parts.length > 0 && <div className="muted">{scoreParts(chosen.score)}</div>}
                  </td>
                  <td data-label="Seeders" className="num">{picked?.judged.seeders ?? "–"}</td>
                  <td data-label="Won on">{wonWords(chosen)}</td>
                </tr>
              </tbody>
            </table>
          </div>
          <Comparisons compared={picked?.judged.compared ?? []} />
        </>
      )}
      {rest.length > 0 && <Steps steps={rest} />}
    </>
  );
}

/** "only acceptable", or "higher score of 4 releases". A retired word an older build stored (#2682) draws raw. */
function wonWords(chosen: Chosen): ReactNode {
  if (chosen.decided_by === "only") return "only acceptable";
  const largest = chosen.largest && chosen.decided_by === "size";
  const of = ` of ${countOf(chosen.acceptable, "Release")}`;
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

function Seen(props: { steps: StepResult[]; offered: Offered[]; picked?: Offered; distinct: number }) {
  const { steps, offered, picked, distinct } = props;
  const names = useNames();
  const searched = steps.flatMap((step) => (step.detail?.name === "searched" ? [{ step, detail: step.detail }] : []));
  if (searched.length === 0 && offered.length === 0) return null;
  const ok = searched.filter(({ step }) => step.outcome === "ok");
  // Before Decide judged them, the sightings are all there is to count.
  const total = distinct || ok.reduce((sum, { detail }) => sum + detail.releases, 0);
  const feed = ok.some(({ detail }) => detail.feed);
  const failed = searched.filter(({ step }) => step.outcome !== "ok");
  const table = (
    <div className="table-scroll">
      <table className="data stack">
        <thead>
          <tr>
            <th>Release</th>
            <th>Size</th>
            <Th tip="column.per_hour">Per hour</Th>
            <Th tip="column.level">Level</Th>
            <th>Seeders</th>
            <th>Tracker</th>
            <th>Why</th>
          </tr>
        </thead>
        <tbody>
          {offered.map((o) => (
            <tr key={o.name} className={o === picked ? "picked" : o.step.outcome !== "accepted" ? "off" : undefined}>
              <td data-label="Release">
                <ReleaseName name={o.name} />
              </td>
              <td data-label="Size" className="num">{sizeWords(o.judged)}</td>
              <td data-label="Per hour" className="num">{perHourWords(o.judged)}</td>
              <td data-label="Level">
                {o.judged.level_name ?? "none"}
                {o.judged.on_target && ", on target"}
              </td>
              <td data-label="Seeders" className="num">{o.judged.seeders ?? "–"}</td>
              <td data-label="Tracker">
                <TrackerNames ids={o.trackers} />
              </td>
              <td data-label="Why">
                {o.step.outcome === "accepted" ? null : o.judged.compared?.length ? (
                  <Comparisons compared={o.judged.compared} />
                ) : (
                  o.judged.ruled_out_words
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
  return (
    <>
      <h4>
        Seen <span className="muted">{countOf(total, "Release")}{feed && " · Feed"}</span>
      </h4>
      {failed.map(({ step, detail }) => (
        <p key={detail.indexer_ids.join()} className="trouble">
          Search failed on {listWords(detail.indexer_ids.map(names.tracker))}: {step.reason}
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
        <table className="data story-steps stack">
          <tbody>
            {steps.map((step, index) => {
              const words = stepWords(step.step, step.stage);
              if (words == null || saidAgain(step, steps.slice(index + 1))) return null;
              return (
                <tr key={index} className={`step-${step.outcome}`}>
                  <td className="step-word">{step.detail?.name === "missed" ? WANT_STATE_LABEL.missing : words}</td>
                  <td>
                    <Outcome step={step} />
                  </td>
                  <td className="muted when"><When at={step.happened_at} /></td>
                </tr>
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
        {step.release_name && <ReleaseName name={step.release_name} />} {compared ? <FileCompared compared={compared} line={step.reason} /> : step.reason}
      </>
    );
  }
  return <>{step.reason}</>;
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
