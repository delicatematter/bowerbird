// The dialogs a Title's page and its Want's page open: Move to, Change match and Remove.
import { useEffect, useState } from "react";
import { call } from "./api";
import { ButtonDanger, ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, Loading, PathName, Poster, toOperationError, useAction, useLoad, useMediaPaths } from "./common";
import { HitAndRuns } from "./hit-and-runs";
import { Modal } from "./modal";
import { say, titleNamed } from "./notice";
import { Lengths } from "./pick";
import { heldRunningSeconds } from "./rematch";
import { navigate } from "./router";
import { movedAs } from "./title-draft";
import { placesOf } from "./title-places";
import type { OperationError, Title, TitleFile, TitleMetadata, TitleMoveOutput, TitleRemoveOutput, TitleSearchOutput } from "./types";
import { MATCHED_NOW, REMOVED_LABEL, countOf, filesMoved, isShow, kindWord, saveRefusalWords, removeWords, sizeLabel, withoutYear, shownError } from "./words";

type Taking = { /** While the choice is being taken. */ busy?: boolean; error?: OperationError; onClose: () => void };

const total = (files: { bytes: number }[]) => files.reduce((sum, file) => sum + file.bytes, 0);

/** Each Media path's own folder. */
export function useRoots(): Map<string, string> {
  const loaded = useMediaPaths();
  return new Map(loaded.status === "ready" ? loaded.value.media_paths.map((one) => [one.media_path_id, one.path] as const) : []);
}

/** `title_move`'s plan for the Media path picked. Nothing is picked until the person picks. */
export function MoveDialog({ title, busy, error, onChoose, onClose }: Taking & { title: Title; onChoose: (plan: TitleMoveOutput) => void }) {
  const [plan, setPlan] = useState<TitleMoveOutput>();
  const [chosen, setChosen] = useState<string>();
  const planning = useAction();
  const roots = useRoots();
  const ask = (to?: string) =>
    planning.run(() => call<TitleMoveOutput>("title_move", { title_id: title.id, plan: true, ...(to ? { media_path_id: to } : {}) }), setPlan);
  useEffect(() => void ask(chosen), [error]);
  // A plan before the pick, or a failed one's, is for another Media path.
  const shown = chosen !== undefined && plan?.to === chosen ? plan : undefined;
  const heading = `Move ${withoutYear(title.name, title.year)}`;
  const at = plan && movedAs(plan, isShow(title.kind));
  return (
    <Modal label={heading} className="move-dialog" busy={!plan && planning.pending} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      {!plan && planning.pending && <Loading />}
      {plan && (
        <>
          <label className="field-over">
            <span className="tone-info">Media path</span>
            <select
              autoFocus
              value={chosen ?? ""}
              disabled={busy}
              onChange={(event) => {
                setChosen(event.target.value);
                void ask(event.target.value);
              }}
            >
              {chosen === undefined && (
                <option value="" disabled>
                  None
                </option>
              )}
              {plan.offered.map((id) => (
                <option key={id}>{id}</option>
              ))}
            </select>
          </label>
          <dl className="from-to">
            <dt>From</dt>
            <dd>
              <Placed root={roots.get(plan.from) ?? plan.from} rest={at ?? ""} />
            </dd>
            <dt className="move-arrow" aria-hidden="true">
              ↓
            </dt>
            <dt>To</dt>
            <dd>{shown && <Placed root={roots.get(shown.to) ?? shown.to} rest={at ?? ""} />}</dd>
          </dl>
          {shown && shown.folder !== null && <p>{filesMoved(shown.files.length, total(shown.files), shown.copies)}</p>}
          {shown?.copies && (
            <p className="tone-info">
              Needs {sizeLabel(shown.needs_bytes)}, {shown.free_bytes == null ? "free space unknown" : `${sizeLabel(shown.free_bytes)} free`}
            </p>
          )}
          {shown?.refused.map((refusal) => {
            const { word, says } = saveRefusalWords(refusal);
            return (
              <p key={`${refusal.cause}:${refusal.reason}`} className="tone-info">
                <strong className="tone-error">{word}</strong> {says}
              </p>
            );
          })}
        </>
      )}
      {planning.error && <ErrorBox error={planning.error} />}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        <ButtonPrimary disabled={busy || planning.pending || !shown || shown.refused.length > 0} onClick={() => shown && onChoose(shown)}>
          Choose
        </ButtonPrimary>
        <ButtonSecondary disabled={busy} onClick={onClose}>
          Cancel
        </ButtonSecondary>
      </div>
    </Modal>
  );
}

const Placed = ({ root, rest }: { root: string; rest: string }) => (
  <code className="path">
    <strong>{root}</strong>
    {rest && <span className="tone-info">/{rest}</span>}
  </code>
);

/** Another entry of the catalog for a matched Title; its files and Want stay. */
export function MatchDialog({ title, files, busy, error, onChoose, onClose }: Taking & { title: Title; files: TitleFile[]; onChoose: (picked: TitleMetadata) => void }) {
  const [typed, setTyped] = useState(title.name);
  const [name, setName] = useState(title.name);
  const [picked, setPicked] = useState<TitleMetadata>();
  useEffect(() => {
    const timer = setTimeout(() => setName(typed.trim()), 400);
    return () => clearTimeout(timer);
  }, [typed]);
  const held = isShow(title.kind) ? undefined : heldRunningSeconds(files);
  const found = useLoad(
    `title_search:rematch:${title.kind}:${name}:${!!held}`,
    async () => (name ? (await call<TitleSearchOutput>("title_search", { kind: title.kind, name, running: held ? true : undefined })).titles : []),
    false,
  );
  const heading = `Change the match of ${withoutYear(title.name, title.year)}`;
  return (
    <Modal label={heading} className="match-dialog" busy={found.status === "loading"} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      <input type="search" aria-label="Name" autoFocus value={typed} onChange={(event) => setTyped(event.target.value)} />
      <div className="dialog-scroll">
        {found.status === "loading" && <Loading />}
        {found.status === "failed" && <ErrorBox error={found.error} />}
        {found.status === "ready" && found.value.length === 0 && name && <p className="muted">Nothing found</p>}
        {found.status === "ready" && (
          <div className="match-list">
            {found.value.map(({ title: one, known }) => {
              const now = known?.title_id === title.id;
              const listed = held ? one.parts[0]?.running_minutes : undefined;
              return (
                <button
                  key={JSON.stringify(one.ids)}
                  type="button"
                  className="match-row"
                  aria-pressed={picked ? picked === one : now}
                  onClick={() => setPicked(now ? undefined : one)}
                >
                  <Poster url={one.poster} small />
                  <span>
                    <span className="type-control">{withoutYear(one.name, one.year)}</span>
                    <span className="type-small tone-info">
                      {[`${kindWord(one.kind)} ${one.year ?? ""}`.trim(), now ? MATCHED_NOW : known && !known.removed && (known.held ? "in the Library" : "wanted")].filter(Boolean).join(", ")}
                    </span>
                    {held && listed ? (
                      <span className="type-small tone-info">
                        <Lengths held={held} listed={listed} />
                      </span>
                    ) : null}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
      {error && <ErrorBox error={error} />}
      <div className="actions">
        <ButtonPrimary disabled={!picked || busy} onClick={() => picked && onChoose(picked)}>
          Choose
        </ButtonPrimary>
        <ButtonSecondary disabled={busy} onClick={onClose}>
          Cancel
        </ButtonSecondary>
      </div>
    </Modal>
  );
}

/** A plan that failed for these may work on a retry: its error shows in full, not as a refusal. */
const TRANSIENT: OperationError["kind"][] = ["unavailable", "internal"];

/**
 * Removes at once, once it has said what that does to the files and the Want, from `title_remove`'s plan. A refused plan
 * (Shadow while removing deletes files) says why and leaves the button off.
 */
export function RemoveDialog({ title, files, wanted, onClose }: { title: Title; files: TitleFile[]; wanted: boolean; onClose: () => void }) {
  const [plan, setPlan] = useState<TitleRemoveOutput>();
  const [refused, setRefused] = useState<OperationError>();
  const removing = useAction();
  const roots = useRoots();
  const ask = () =>
    call<TitleRemoveOutput>("title_remove", { title_id: title.id, plan: true }).then(setPlan, (error: unknown) => setRefused(toOperationError(error)));
  useEffect(() => void ask(), []);
  // A refused removal plans again, so the button does only what is shown.
  const remove = (shown: TitleRemoveOutput) =>
    void removing
      .run(
        () => call<TitleRemoveOutput>("title_remove", { title_id: title.id, deletes_files: shown.deletes_files }),
        () => {
          say({ word: REMOVED_LABEL, ...titleNamed(title) });
          navigate("/");
        },
      )
      .then((removed) => {
        if (removed) return;
        setPlan(undefined);
        void ask();
      });
  const heading = `Remove ${withoutYear(title.name, title.year)}?`;
  const deletes = !!plan?.deletes_files && plan.files > 0;
  return (
    <Modal label={heading} className="remove-dialog" busy={!plan && !refused} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      {!plan && !refused && <Loading />}
            {refused && !TRANSIENT.includes(refused.kind) && (
        <p className="tone-error">
          Not removed: {shownError(refused.message)}
        </p>
      )}
      {(plan || refused) && files.length > 0 && (
        <div className="remove-files">
          {plan && <p>{removeWords(plan, wanted)}:</p>}
          {placesOf(files, true).map(({ media_path_id, path }) => (
            <PathName key={`${media_path_id}/${path}`} path={`${roots.get(media_path_id) ?? media_path_id}/${path}`} />
          ))}
          <p className="tone-info">
            {countOf(plan?.files ?? files.length, "file")}, {sizeLabel(total(files))}
          </p>
        </div>
      )}
      {plan && files.length === 0 && <p>{removeWords(plan, wanted)}</p>}
      {plan && plan.kept.length > 0 && (
        <div>
          Kept, shared with others:
          <ul>
            {plan.kept.map((reason) => (
              <li key={reason}>{reason}</li>
            ))}
          </ul>
        </div>
      )}
      {plan && <HitAndRuns lines={plan.hit_and_run} />}
      {refused && TRANSIENT.includes(refused.kind) && <ErrorBox error={refused} />}
      {removing.error && <ErrorBox error={removing.error} />}
      <div className="actions">
        <ButtonDanger disabled={!plan || removing.pending} onClick={() => plan && remove(plan)}>
          {removing.pending ? "Removing…" : deletes ? "Remove and delete" : "Remove"}
        </ButtonDanger>
        <ButtonSecondary disabled={removing.pending} onClick={onClose}>
          Cancel
        </ButtonSecondary>
      </div>
    </Modal>
  );
}
