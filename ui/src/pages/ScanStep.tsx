// Setup's Scan step: how far each Media path's scan is, then the import from Radarr and Sonarr. Once all ended, what the Library holds and what is left for a person.
import { useEffect, useRef, useState, type ComponentProps, type ReactNode, type RefObject } from "react";
import { call, type OperationError } from "../api";
import { ButtonSecondary } from "../button";
import { Empty, ErrorBox, Loading, announceChange, PathName, useAction, useLibraryConfig, useLoad } from "../common";
import { CountedReels, ImportReels } from "../film";
import { FormHold } from "../form-hold";
import { Help } from "../help";
import { isIssue } from "../import-rows";
import { ImportScreen, everyListed, importChanged } from "../import-screen";
import { rereadsLibrary, type LiveMessage } from "../live";
import { importWaits, readUntil } from "../onboarding";
import { ListHead } from "../page-head";
import { refusalLabel, refusalWords, useScanProgress } from "../scan";
import { allScanned, broughtIn, broughtWords, filesNotFound, posterMix, scanShown, scanSucceeded, scansToStart, type SavedPath } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import { TitleCard } from "../title-card";
import type { Kind, LibraryScanOutput, LibraryUnmatchedOutput, MediaPathListOutput, MediaPathStatus, ScanProgress, TitleListOutput } from "../types";
import { wholeCountOf } from "../words";
import { importRunChanged, loadImport } from "./ImportStep";
import { entriesOf } from "./MediaPathsStep";
import { UnseenFolders } from "./UnseenFolders";

/** The files Radarr and Sonarr have where no Media path is. */
function Outside({ paths }: { paths: string[] }) {
  if (paths.length === 0) return null;
  return (
    <details>
      <summary>Outside every Media path</summary>
      <ul>
        {paths.map((path) => (
          <li key={path}>
            <code>{path}</code>
          </li>
        ))}
      </ul>
    </details>
  );
}

/** One Media path: its name, its folder and how far its scan is. */
function PathScan({ path, live }: { path: MediaPathStatus; live?: ScanProgress }) {
  const { refused } = path;
  const { share, words } = scanShown(path, live);
  const far = share === undefined ? <span className="tone-info">{words}</span> : <CountedReels share={share} words={words} />;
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
        far
      )}
    </li>
  );
}

const POSTERS = 8;
/** How many of each kind are read for them: the newest may have no poster yet. */
const READ_FOR_POSTERS = 60;

type Held = { titles: TitleListOutput["items"]; films: number; shows: number; full: boolean };

async function loadHeld(): Promise<Held> {
  const read = (kind: Kind) => call<TitleListOutput>("title_list", { held: true, kinds: [kind], sort: "added", limit: READ_FOR_POSTERS, counts: false });
  const [films, shows] = await Promise.all([read("film"), read("show")]);
  const drawn = (list: TitleListOutput) => list.items.filter((one) => one.title.poster);
  const full = [films, shows].every((list) => drawn(list).length >= Math.min(POSTERS, list.total));
  return { titles: posterMix(drawn(films), drawn(shows), POSTERS), films: films.total, shows: shows.total, full };
}

/** Until either kind could fill the row: a poster comes only once its Title is looked up. */
const heldChanged = (change: LiveMessage, { full }: Held) => !full && rereadsLibrary(change, () => true);

/** The scans that ended, as one line that opens to them. `posters`: the first of what the Library holds. */
function Ended({ paths, posters, taking }: { paths: MediaPathStatus[]; posters: boolean; taking: RefObject<boolean> }) {
  const [open, setOpen] = useState(false);
  const held = useLoad("setup:held", loadHeld, (change, value) => !taking.current && heldChanged(change, value));
  if (held.status === "failed") return <ErrorBox error={held.error} />;
  if (held.status !== "ready") return <Loading />;
  const { titles, films, shows } = held.value;
  const files = { held: paths.reduce((sum, one) => sum + one.held.files, 0), found: paths.reduce((sum, one) => sum + (one.last_scan?.files ?? 0), 0) };
  return (
    <>
      <button type="button" className="season-open scan-ended" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="chevron" aria-hidden="true" />
        <span>{broughtIn({ ...files, films, shows })}</span>
      </button>
      {open && <Paths paths={paths.filter(scanSucceeded)} />}
      {posters && titles.length > 0 && (
        <ul className="grid one-line">
          {titles.map((one) => (
            <TitleCard key={one.title.id} summary={one} noTrackerYet />
          ))}
        </ul>
      )}
    </>
  );
}

function Paths({ paths, live, children }: { paths: MediaPathStatus[]; live?: ReadonlyMap<string, ScanProgress>; children?: ReactNode }) {
  return (
    <ul className="scan-paths">
      {paths.map((path) => (
        <PathScan key={path.media_path_id} path={path} live={live?.get(path.media_path_id)} />
      ))}
      {children}
    </ul>
  );
}

const listsPaths = () => call<MediaPathListOutput>("media_path_list");

/** Read in one go, the list last: a scan or import read as ended has its files in it. What is listed is not known before. */
async function loadScans() {
  const [{ media_paths }, run] = [await listsPaths(), await loadImport()];
  const quiet = !run.running && media_paths.every((one) => !one.scanning);
  return { media_paths, run, listed: quiet ? (await everyListed()).rows : [] };
}

const scansChanged = (change: LiveMessage) =>
  importRunChanged(change) || importChanged(change) || (change.kind === "nudge" && change.nudge.name === "scan") || (change.kind === "event" && change.event.name === "config_applied");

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
  const live = useScanProgress();
  // Taking in what is ticked reads nothing again until its end, so the page does not move under it.
  const taking = useRef(false);
  const scans = useLoad("setup:scans", loadScans, (change) => !taking.current && scansChanged(change));
  const work = useAction();
  const next = useStepNext(props.onNext);
  const answer = useRef<() => Promise<boolean>>(async () => true);
  const [checking, setChecking] = useState(false);
  // Once for each: a scan that is refused waits for Next.
  const started = useRef(new Set<string>());
  const starts = scans.status === "ready" ? scansToStart(scans.value.media_paths) : [];
  useEffect(() => {
    const fresh = starts.filter((id) => !started.current.has(id));
    fresh.forEach((id) => started.current.add(id));
    if (fresh.length > 0) void work.run(() => Promise.all(fresh.map(scan)));
  }, [starts.join("\n")]);
  const failed = [library, scans].find((one) => one.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (library.status !== "ready" || scans.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  const { media_paths: paths, run, listed } = scans.value;
  if (paths.length === 0)
    return (
      <>
        <Empty title="No Media paths" />
        <StepButtons next={next} disabled onNext={() => undefined} skip={skip} />
      </>
    );
  const { running, counts, brought, compared, unseen } = run;
  const waits = importWaits(run);
  const error = props.error ?? run.error;
  // Refused ones too; the import is shown only then.
  const ended = paths.every((one) => scanSucceeded(one) || (!one.scanning && one.refused));
  // A failed import that can be tried again keeps Next.
  const done = allScanned(paths, names) && !running && !waits && !(error && onImport);
  const notFound = done && compared ? filesNotFound(compared) : 0;
  const issues = listed.filter(isIssue).length;
  const words = broughtWords(brought);
  const pause = () => new Promise((done) => setTimeout(done, ASK_MS));
  /** What went wrong is tried again. What that brings to this page is looked at before the next press. */
  const apply = async (): Promise<boolean> => {
    const refused = paths.filter((one) => one.refused);
    if (refused.length > 0) {
      if (!(await work.run(() => Promise.all(refused.map((one) => scan(one.media_path_id)))))) return false;
      const done = await readUntil(
        listsPaths,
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
    const { total } = await call<LibraryUnmatchedOutput>("library_unmatched", { limit: 1 });
    return total === 0;
  };
  const placed = (at: Parameters<typeof props.onPlaced>[0]) => props.onPlaced(at, entriesOf((saved ?? {}) as Record<string, unknown>));
  if (done) {
    return (
      <>
        <div className="paths-step">
          <Ended paths={paths} posters taking={taking} />
          {error && <ErrorBox error={error} />}
          {notFound > 0 && <p className="trouble">Radarr and Sonarr have {wholeCountOf(notFound, "file")} not found here</p>}
          <Outside paths={run.outside} />
        </div>
        {issues > 0 ? (
          <section aria-label="Issues">
            <ListHead
              title={
                <>
                  Issues <span className="count">{issues}</span> <Help tip="import.issues" about="Issues" />
                </>
              }
            />
            <ImportScreen setup={{ onTaking: (now) => (taking.current = now), onTaken: props.onNext, goOn: props.onNext }} />
          </section>
        ) : (
          <div className="actions step-buttons">
            <span className="step-skip">
              <ButtonSecondary onClick={props.onNext}>Continue</ButtonSecondary>
            </span>
          </div>
        )}
      </>
    );
  }
  const moving = ended && !running ? paths.filter((one) => !scanSucceeded(one)) : paths;
  return (
    <FormHold>
      <div className="paths-step">
        {words && moving === paths && <p>{words}</p>}
        {moving.length < paths.length && <Ended paths={paths} posters={false} taking={taking} />}
        {(moving.length > 0 || running) && (
          <Paths paths={moving} live={live}>
            {running && ended && (
              <li>
                <span>Importing</span>
                <ImportReels done={counts.done} of={counts.films + counts.shows} unit="Title" />
              </li>
            )}
          </Paths>
        )}
        <UnseenFolders unseen={unseen} answer={answer} onChecking={setChecking} onPlaced={placed} />
        {error && <ErrorBox error={error} />}
        {work.error && <ErrorBox error={work.error} />}
      </div>
      <StepButtons next={next} busy={running || !ended} disabled={checking} onNext={() => next.press(apply)} skip={skip} />
    </FormHold>
  );
}
