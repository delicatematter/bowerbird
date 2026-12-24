// Setup's Scan step: how far each Media path's scan is, then the import from Radarr and Sonarr, then what is left on disk to import.
import { useRef, type ComponentProps } from "react";
import type { OperationError } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { CountedBar, ErrorBox, Loading, PathName, useAction, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { Help } from "../help";
import { IMPORTABLE } from "../import-rows";
import { ImportScreen, everyListed, importChanged } from "../import-screen";
import { imported, importWaits } from "../onboarding";
import { ListHead } from "../page-head";
import { ScanButton, refusalLabel, refusalWords, useScanProgress } from "../scan";
import { allScanned, broughtWords, filesNotFound, scanShown, scanSucceeded, type SavedPath } from "../setup-arr";
import type { ImportCounts, ImportGetOutput, MediaPathStatus, ScanProgress, SkipReason } from "../types";
import { wholeCountOf, wholeNumber } from "../words";
import { Facts, importRunChanged, loadImport, type Fact } from "./ImportStep";
import { entriesOf } from "./MediaPathsStep";
import { UnseenFolders } from "./UnseenFolders";

const OUTSIDE = "Outside every Media path";

const SKIP_LABEL: Record<SkipReason, string> = {
  no_ids: "Skipped, no ids",
  removed: "Skipped, removed here",
  files_elsewhere: "Skipped, files elsewhere",
  unmonitored: "Skipped, unmonitored",
  nothing_wanted: "Skipped, nothing wanted",
  ended: "Skipped, ended",
  locked: "Skipped, Locked",
};

function resultRows(counts: ImportCounts): Fact[] {
  const skipped = Object.entries(counts.skipped_by) as [SkipReason, number][];
  const rows: Fact[] = [
    ["Titles added", counts.titles_added],
    ["Wants added", counts.wants_added],
    ["Locked", counts.locked],
    ["Files adopted", counts.files_adopted],
    ["Files known", counts.files_known],
    ["Files moved", counts.files_moved],
    [OUTSIDE, counts.files_outside],
    ["Not on disk", counts.files_not_found],
    ["Not loaded", counts.files_absent],
    ["Tags added", counts.tags_added],
    ...skipped.map(([reason, n]): Fact => [SKIP_LABEL[reason], n]),
  ];
  return rows.filter(([label, value]) => value > 0 || label === "Files adopted" || label === "Wants added");
}

/** What the last import did; nothing before the first. A restart forgets its counts. */
function ImportRan({ state }: { state: ImportGetOutput }) {
  const forgotten = state.finished_at === null;
  if (forgotten && !imported(state)) return null;
  return (
    <section aria-label="Import">
      <h2>
        {state.error ? "Stopped" : "Imported"}{" "}
        {!forgotten && (
          <span className="count">
            {state.counts.done} of {state.counts.films + state.counts.shows}
          </span>
        )}
      </h2>
      {!forgotten && <Facts rows={resultRows(state.counts)} />}
      {state.outside.length > 0 && (
        <details>
          <summary>{OUTSIDE}</summary>
          <ul>
            {state.outside.map((path) => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

/** One Media path: its name, its folder and how far its scan is. Why it could not be read stays until a scan ends, so Scan moves nothing. */
function PathScan({ path, live }: { path: MediaPathStatus; live?: ScanProgress }) {
  const { refused } = path;
  const bar = <CountedBar {...scanShown(path, live)} />;
  return (
    <li>
      <span>
        {path.media_path_id}
        <span className="cell-note">
          <PathName path={path.path} />
        </span>
      </span>
      {refused ? (
        <span className="scan-refused">
          <span className="tone-error">
            {refusalLabel(refused)} · {refusalWords(refused)}
          </span>
          {path.scanning ? bar : <ScanButton mediaPath={path.media_path_id} />}
        </span>
      ) : (
        bar
      )}
    </li>
  );
}

/**
 * `names`: the Media paths just saved, waited for until they are listed. `onImport`: imports again, while the page has
 * the addresses and keys.
 */
export function ScanStep(props: {
  names: string[];
  onPlaced: (placed: Parameters<ComponentProps<typeof UnseenFolders>["onPlaced"]>[0], saved: SavedPath[]) => void;
  error?: OperationError;
  onImport?: () => Promise<void>;
  onNext: () => void;
  onBack: () => void;
}) {
  const { names, onImport, onNext, onBack } = props;
  const library = useLibraryConfig();
  const media = useMediaPaths();
  const live = useScanProgress();
  // Taking in what is ticked reads nothing again until its end, so the page does not move under it.
  const taking = useRef(false);
  const importing = useRef(false);
  // A Want matched, a file found or a scan ended moves the counts. An import says so itself, every few Titles.
  const run = useLoad("import_get", loadImport, (change) => !taking.current && (importRunChanged(change) || (change.kind === "event" && !importing.current)));
  const listed = useLoad("library_unmatched:every", everyListed, (change) => !taking.current && importChanged(change));
  const again = useAction();
  const failed = [library, media, run, listed].find((one) => one.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (library.status !== "ready" || media.status !== "ready" || run.status !== "ready" || listed.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  const paths = media.value.media_paths;
  const { running, counts, brought, compared, unseen } = run.value;
  importing.current = running;
  const waits = importWaits(run.value);
  const waiting = listed.value.rows.filter((row) => IMPORTABLE.includes(row.reason));
  const busy = running || again.pending;
  const scanned = allScanned(paths, names);
  // Until the import ends, its own files are among those waiting.
  const settled = !busy && !waits;
  // What is found is known once every scan and the import ended.
  const known = compared && scanned && settled ? compared : undefined;
  const notFound = known ? filesNotFound(known) : 0;
  const words = broughtWords(brought);
  const error = props.error ?? run.value.error;
  const onDisk = scanned && settled && waiting.length > 0;
  // Refused ones too; the import is shown only then.
  const ended = paths.every((one) => scanSucceeded(one) || (!one.scanning && one.refused));
  const change = (taking: boolean) => (
    <ButtonSecondary disabled={taking || busy || !ended} onClick={onBack}>
      Change paths
    </ButtonSecondary>
  );
  return (
    <>
      <div className="paths-step">
        {words && <p>{words}</p>}
        <ul className="scan-paths">
          {paths.map((path) => (
            <PathScan key={path.media_path_id} path={path} live={live.get(path.media_path_id)} />
          ))}
          {running && ended && (
            <li>
              <span>Importing</span>
              <CountedBar running share={counts.done / Math.max(1, counts.films + counts.shows)} words={`${wholeNumber(counts.done)} of ${wholeCountOf(counts.films + counts.shows, "Title")}`} />
            </li>
          )}
        </ul>
        <UnseenFolders unseen={unseen} onPlaced={(placed) => props.onPlaced(placed, entriesOf((saved ?? {}) as Record<string, unknown>))} />
        {error && <ErrorBox error={error}>{onImport && <ButtonSecondary onClick={() => void again.run(onImport)}>Import again</ButtonSecondary>}</ErrorBox>}
        {again.error && <ErrorBox error={again.error} />}
        {notFound > 0 && <p className="trouble">Radarr and Sonarr have {wholeCountOf(notFound, "file")} not found here</p>}
        {!!known?.not_matched && <p>{wholeCountOf(known.not_matched, "Want")} not looked up yet</p>}
        {!running && (!onDisk || error) && <ImportRan state={run.value} />}
        {!onDisk && (
          <p className="actions">
            <ButtonPrimary disabled={busy || waits || !scanned} onClick={onNext}>
              Next
            </ButtonPrimary>
            {change(false)}
          </p>
        )}
      </div>
      {onDisk && (
        <section aria-label="On disk">
          <ListHead
            title={
              <>
                On disk <Help tip="import.to_import" about="On disk" />
              </>
            }
          />
          <ImportScreen setup={{ onSkip: onNext, onTaking: (now) => (taking.current = now), beside: change }} />
        </section>
      )}
    </>
  );
}
