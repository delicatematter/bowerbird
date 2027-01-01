// The dialogs a Title's page and its Want's page open: Move to, Change match, Remove, and the one before a save that deletes.
import { useEffect, useState } from "react";
import { call } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, Loading, PathName, toOperationError, useAction, useMediaPaths } from "./common";
import { ConfirmDialog } from "./confirm";
import { HitAndRuns } from "./hit-and-runs";
import { MatchList, useMatchSearch } from "./match-list";
import { Modal } from "./modal";
import { heldRunningSeconds } from "./rematch";
import { navigate } from "./router";
import { movedAs, seasonsSaid } from "./title-draft";
import { placesOf } from "./title-places";
import type { Found, OperationError, Title, TitleFile, TitleMetadata, TitleMoveOutput, TitleDeleteOutput, TitleUpdateOutput } from "./types";
import { DELETING_LABEL, countOf, filesLeft, filesMoved, isShow, saveRefusalWords, removeWords, seasonLabel, sizeLabel, withoutYear, shownError } from "./words";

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
      <div className="actions">
        <ButtonPrimary disabled={busy || planning.pending || !shown || shown.refused.length > 0} onClick={() => shown && onChoose(shown)}>
          Choose
        </ButtonPrimary>
        <ButtonSecondary disabled={busy} onClick={onClose}>
          Cancel
        </ButtonSecondary>
      </div>
      {planning.error && <ErrorBox error={planning.error} />}
      {error && <ErrorBox error={error} />}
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
  const [picked, setPicked] = useState<Found>();
  const search = useMatchSearch(title.kind, typed, isShow(title.kind) ? undefined : heldRunningSeconds(files));
  const isNow = ({ known }: Found) => known?.title_id === title.id;
  const heading = `Change the match of ${withoutYear(title.name, title.year)}`;
  return (
    <Modal label={heading} className="match-dialog" busy={search.found.status === "loading"} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      <input type="search" aria-label="Name" autoFocus value={typed} onChange={(event) => (setTyped(event.target.value), setPicked(undefined))} />
      <MatchList {...search} picked={picked} isNow={isNow} onPick={(one) => setPicked(isNow(one) ? undefined : one)} />
      {/* Above the buttons: the list mostly fills the window, and a box under them would push them up (rule 34). */}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        <ButtonPrimary disabled={!picked || busy} onClick={() => picked && onChoose(picked.title)}>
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
 * Removes at once, once it has said what that does to the files and the Want, from `title_delete`'s plan. A refused plan
 * (Shadow while removing deletes files) says why and leaves the button off. Files it did not delete go to `onLeft`, each with why.
 */
export function RemoveDialog({ title, files, wanted, onLeft, onClose }: { title: Title; files: TitleFile[]; wanted: boolean; onLeft: (reasons: string[]) => void; onClose: () => void }) {
  const [plan, setPlan] = useState<TitleDeleteOutput>();
  const [refused, setRefused] = useState<OperationError>();
  const roots = useRoots();
  const ask = () =>
    call<TitleDeleteOutput>("title_delete", { title_id: title.id, plan: true }).then(setPlan, (error: unknown) => setRefused(toOperationError(error)));
  useEffect(() => void ask(), []);
  // A refused removal plans again, so the button does only what is shown.
  const remove = async () => {
    try {
      const { kept } = await call<TitleDeleteOutput>("title_delete", { title_id: title.id, deletes_files: plan?.deletes_files });
      const unplanned = kept.filter((reason) => !plan?.kept.includes(reason));
      if (unplanned.length > 0) return onLeft(unplanned);
    } catch (error) {
      setPlan(undefined);
      void ask();
      throw error;
    }
    navigate("/");
  };
  const heading = `Remove ${withoutYear(title.name, title.year)}?`;
  const deletes = !!plan?.deletes_files && plan.files > 0;
  return (
    <ConfirmDialog title={heading} className="remove-dialog" busy={!plan && !refused} action={!plan && refused ? undefined : deletes ? "Remove and delete" : "Remove"} doing={DELETING_LABEL.Remove} onConfirm={remove} onClose={onClose}>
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
              <li key={reason}>{shownError(reason)}</li>
            ))}
          </ul>
        </div>
      )}
      {plan && <HitAndRuns lines={plan.hit_and_run} />}
      {refused && TRANSIENT.includes(refused.kind) && <ErrorBox error={refused} />}
    </ConfirmDialog>
  );
}

/** The files a removal or a save did not delete, each with why. */
export function FilesLeftDialog({ reasons, onClose }: { reasons: string[]; onClose: () => void }) {
  return (
    <ConfirmDialog title="Files not deleted" className="remove-dialog" cancel="Close" onConfirm={onClose} onClose={onClose}>
      <div className="dialog-scroll">
        {filesLeft(reasons).map(({ why, files }) => (
          <div key={why} className="remove-files">
            <p>
              {why}
              {files.length > 0 && ":"}
            </p>
            {files.map((path) => (
              <PathName key={path} path={path} file />
            ))}
          </div>
        ))}
      </div>
    </ConfirmDialog>
  );
}

/** Asked before a save that deletes files of seasons, and only about those. */
export function DeleteSeasonsDialog({ title, deleted, onConfirm, onClose }: { title: Pick<Title, "name" | "year">; deleted: TitleUpdateOutput["deleted"]; onConfirm: () => void; onClose: () => void }) {
  return (
    <ConfirmDialog title={`Delete ${seasonsSaid(deleted.map(({ season }) => season))} of ${withoutYear(title.name, title.year)}?`} className="remove-dialog" action="Save and delete" onConfirm={onConfirm} onClose={onClose}>
      <div className="dialog-scroll">
        {deleted.map(({ season, folder, files, bytes }) => (
          <div key={season} className="remove-files">
            <p>
              Permanently deletes {seasonLabel(season).toLowerCase()}, {countOf(files, "file")}, {sizeLabel(bytes)}:
            </p>
            <PathName path={folder} />
          </div>
        ))}
      </div>
    </ConfirmDialog>
  );
}
