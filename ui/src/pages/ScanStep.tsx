// Setup's Scan step: how far each Media path's scan is, then the import from Radarr and Sonarr, then what is left on disk to import.
import { useEffect, useRef, useState, type ComponentProps, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { CountedBar, Empty, ErrorBox, Loading, announceChange, PathName, useAction, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { ImportReels } from "../film";
import { FormHold } from "../form-hold";
import { Help } from "../help";
import { IMPORTABLE } from "../import-rows";
import { ImportScreen, everyListed, importChanged } from "../import-screen";
import { imported, importWaits, readUntil } from "../onboarding";
import { ListHead } from "../page-head";
import { refusalLabel, refusalWords, useScanProgress } from "../scan";
import { allScanned, broughtWords, filesNotFound, scanShown, scanSucceeded, scansToStart, type SavedPath } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import type { ImportCounts, ImportGetOutput, LibraryScanOutput, LibraryUnmatchedOutput, MediaPathListOutput, MediaPathStatus, ScanProgress, SkipReason } from "../types";
import { wholeCountOf } from "../words";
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

/** One Media path: its name, its folder and how far its scan is. */
function PathScan({ path, live }: { path: MediaPathStatus; live?: ScanProgress }) {
  const { refused } = path;
  return (
    <li>
      <span>
        {path.media_path_id}
        <span className="cell-note">
          <PathName path={path.path} />
        </span>
      </span>
      {refused && !path.scanning ? (
        <span className="tone-error">
          {refusalLabel(refused)} · {refusalWords(refused)}
        </span>
      ) : (
        <CountedBar {...scanShown(path, live)} />
      )}
    </li>
  );
}

/** How often a running scan or import is asked whether it ended. */
const ASK_MS = 1000;

const scan = (media_path_id: string) => call<LibraryScanOutput>("library_scan", { media_path_id });

/**
 * Scans every Media path not scanned yet as soon as it opens. `names`: the Media paths just saved, waited for until they
 * are listed. `onImport`: imports again, while the page has the addresses and keys.
 */
export function ScanStep(props: {
  names: string[];
  onPlaced: (placed: Parameters<ComponentProps<typeof UnseenFolders>["onPlaced"]>[0], saved: SavedPath[]) => void;
  error?: OperationError;
  onImport?: () => Promise<void>;
  onNext: () => void;
  skip: ReactNode;
}) {
  const { names, onImport, skip } = props;
  const library = useLibraryConfig();
  const media = useMediaPaths();
  const live = useScanProgress();
  // Taking in what is ticked reads nothing again until its end, so the page does not move under it.
  const taking = useRef(false);
  const importing = useRef(false);
  // A Want matched, a file found or a scan ended moves the counts. An import says so itself, every few Titles.
  const run = useLoad("import_get", loadImport, (change) => !taking.current && (importRunChanged(change) || (change.kind === "event" && !importing.current)));
  const listed = useLoad("library_unmatched:every", everyListed, (change) => !taking.current && importChanged(change));
  const work = useAction();
  const next = useStepNext(props.onNext);
  const answer = useRef<() => Promise<boolean>>(async () => true);
  const [checking, setChecking] = useState(false);
  // Once for each: a scan that is refused waits for Next.
  const started = useRef(new Set<string>());
  const starts = media.status === "ready" ? scansToStart(media.value.media_paths) : [];
  useEffect(() => {
    const fresh = starts.filter((id) => !started.current.has(id));
    fresh.forEach((id) => started.current.add(id));
    if (fresh.length > 0) void work.run(() => Promise.all(fresh.map(scan)));
  }, [starts.join("\n")]);
  const failed = [library, media, run, listed].find((one) => one.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (library.status !== "ready" || media.status !== "ready" || run.status !== "ready" || listed.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  const paths = media.value.media_paths;
  if (paths.length === 0)
    return (
      <>
        <Empty title="No Media paths" />
        <StepButtons next={next} disabled onNext={() => undefined} skip={skip} />
      </>
    );
  const { running, counts, brought, compared, unseen } = run.value;
  importing.current = running;
  const waits = importWaits(run.value);
  const waiting = listed.value.rows.filter((row) => IMPORTABLE.includes(row.reason));
  const scanned = allScanned(paths, names);
  // Until the import ends, its own files are among those waiting.
  const settled = !running && !waits;
  // What is found is known once every scan and the import ended.
  const known = compared && scanned && settled ? compared : undefined;
  const notFound = known ? filesNotFound(known) : 0;
  const words = broughtWords(brought);
  const error = props.error ?? run.value.error;
  // An import that failed is tried again first.
  const onDisk = scanned && settled && waiting.length > 0 && !(error && onImport);
  // Refused ones too; the import is shown only then.
  const ended = paths.every((one) => scanSucceeded(one) || (!one.scanning && one.refused));
  const pause = () => new Promise((done) => setTimeout(done, ASK_MS));
  /** What went wrong is tried again. What that brings to this page is looked at before the next press. */
  const apply = async (): Promise<boolean> => {
    const refused = paths.filter((one) => one.refused);
    if (refused.length > 0) {
      if (!(await work.run(() => Promise.all(refused.map((one) => scan(one.media_path_id)))))) return false;
      const done = await readUntil(
        () => call<MediaPathListOutput>("media_path_list"),
        ({ media_paths }) => media_paths.every((one) => !one.scanning),
        next.stands,
        pause,
      );
      if (!done || !allScanned(done.media_paths)) return false;
    }
    if (waits && !(await answer.current())) return false;
    if (error && onImport) await onImport();
    const now = await readUntil(loadImport, (state) => !state.running, next.stands, pause);
    announceChange();
    if (!now || now.error || importWaits(now)) return false;
    const { total } = await call<LibraryUnmatchedOutput>("library_unmatched", { reasons: [...IMPORTABLE], limit: 1 });
    return total === 0;
  };
  return (
    <FormHold>
      <div className="paths-step">
        {words && <p>{words}</p>}
        <ul className="scan-paths">
          {paths.map((path) => (
            <PathScan key={path.media_path_id} path={path} live={live.get(path.media_path_id)} />
          ))}
          {running && ended && (
            <li>
              <span>Importing</span>
              <ImportReels done={counts.done} of={counts.films + counts.shows} unit="Title" />
            </li>
          )}
        </ul>
        <UnseenFolders unseen={unseen} answer={answer} onChecking={setChecking} onPlaced={(placed) => props.onPlaced(placed, entriesOf((saved ?? {}) as Record<string, unknown>))} />
        {error && <ErrorBox error={error} />}
        {work.error && <ErrorBox error={work.error} />}
        {notFound > 0 && <p className="trouble">Radarr and Sonarr have {wholeCountOf(notFound, "file")} not found here</p>}
        {!!known?.not_matched && <p>{wholeCountOf(known.not_matched, "Want")} not looked up yet</p>}
        {!running && (!onDisk || error) && <ImportRan state={run.value} />}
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
          <ImportScreen setup={{ onTaking: (now) => (taking.current = now), skip }} />
        </section>
      )}
      {!onDisk && <StepButtons next={next} busy={running || !ended} disabled={checking} onNext={() => next.press(apply)} skip={skip} />}
    </FormHold>
  );
}
