// Setup's Scan step: how far each Media path's scan is, then the import from Radarr and Sonarr. Once all ended, what the Library holds and what is left for a person.
import { useEffect, useRef, useState, type ComponentProps, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { ButtonSecondary } from "../button";
import { Empty, ErrorBox, Loading, announceChange, PathName, remember, useAction, useLibraryConfig, useLoad } from "../common";
import { CountedReels, ImportReels } from "../film";
import { Help } from "../help";
import { isIssue } from "../import-rows";
import { ImportScreen, LISTED, everyListed, importChanged } from "../import-screen";
import type { LiveMessage } from "../live";
import { importWaits, readUntil } from "../onboarding";
import { ListHead } from "../page-head";
import { platesFor } from "../plate-colors";
import { refusalLabel, refusalWords, useScanProgress } from "../scan";
import { allScanned, broughtIn, entriesOf, posterMix, scanShown, scanSucceeded, scannedSince, scansToAsk, scansToStart, titlesNotFound, type SavedPath } from "../setup-arr";
import { cardsOnce } from "../setup-cards";
import { StepButtons, useStepNext } from "../step-buttons";
import { TitleCard } from "../title-card";
import type { Kind, LibraryScanOutput, LibraryUnmatchedOutput, MediaPathListOutput, MediaPathStatus, ScanProgress, TitleReadOutput, TitleListOutput, TitleRefreshOutput, TitleSummary } from "../types";
import { UNMATCHABLE_SHORT, wholeCountOf } from "../words";
import { importRunChanged, loadImport } from "./ImportStep";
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

const CARDS = 8;
/** How long the finished rows are seen before they fold into one line. */
const SEEN_MS = 2000;
/** How long the cards are waited for: after a scan seen here, and in a step opened with all of it ended. */
const LATE_MS = 10_000;
const LATE_OPENED_MS = 2000;

const after = (ms: number) => new Promise((done) => setTimeout(done, ms));

const heldOf = (kind: Kind, limit: number) => call<TitleListOutput>("title_list", { held: true, kinds: [kind], sort: "added", limit, counts: false });

async function newest(): Promise<TitleSummary[]> {
  const [films, shows] = await Promise.all([heldOf("film", CARDS), heldOf("show", CARDS)]);
  return posterMix(films.items, shows.items, CARDS);
}

/** Its metadata now, ahead of the rest of the Library. The worker may be at it already: then only what it read counts. */
async function lookUp({ title: { id } }: TitleSummary, signal: AbortSignal): Promise<TitleSummary> {
  const read = (title_id: string) => call<TitleReadOutput>("title_read", { title_id, seasons: [] }, signal);
  const matched = await call<TitleRefreshOutput>("title_refresh", { title_id: id }, signal).then(
    ({ refreshed }) => refreshed[0]?.title_id ?? id,
    () => id,
  );
  return read(matched);
}

/** Its poster in the browser, and a show's plates, so the card is whole at once. */
async function drawn({ title }: TitleSummary) {
  const url = title.poster ?? "";
  // First: its fetch is another kind, which takes the poster's place in the browser's memory.
  if (title.kind === "show") await platesFor(url);
  const poster = new Image();
  poster.src = url;
  await poster.decode();
}

/** The scans that ended, as one line that opens to them, over the cards. */
function Ended({ paths, films, shows, cards }: { paths: MediaPathStatus[]; films: number; shows: number; cards: TitleSummary[] }) {
  const [open, setOpen] = useState(false);
  const found = paths.reduce((sum, one) => sum + (one.last_scan?.files ?? 0), 0);
  return (
    <>
      <button type="button" className="season-open scan-ended" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="chevron" aria-hidden="true" />
        <span>{broughtIn({ found, films, shows })}</span>
      </button>
      {open && <Paths paths={paths} />}
      {cards.length > 0 && (
        <ul className="grid one-line">
          {cards.map((one) => (
            <TitleCard key={one.title.id} summary={one} settled />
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
  if (!quiet) return { media_paths, run, quiet, issues: 0, films: 0, shows: 0 };
  const [listed, films, shows] = await Promise.all([everyListed(), heldOf("film", 1), heldOf("show", 1)]);
  // The list under Not imported opens with it, not with Loading.
  remember(LISTED, listed);
  return { media_paths, run, quiet, issues: listed.rows.filter(isIssue).length, films: films.total, shows: shows.total };
}

const scansChanged = (change: LiveMessage) =>
  importRunChanged(change) || importChanged(change) || (change.kind === "nudge" && change.nudge.name === "scan") || (change.kind === "event" && change.event.name === "config_applied");

/** How often a running scan or import is asked whether it ended. */
const ASK_MS = 1000;

const scan = (media_path_id: string) => call<LibraryScanOutput>("library_scan", { media_path_id });
/** The list may be older than a scan that ended since, or one the save itself started: the server leaves those out. */
const scanFirst = (media_path_id: string) => call<LibraryScanOutput>("library_scan", { media_path_id, unscanned: true });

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
  // The end, once reached: it stays while a later scan or import runs, so the page does not go back to the rows.
  const over = useRef<Awaited<ReturnType<typeof loadScans>>>(undefined);
  // Picked once each time the step opens.
  const [cards, setCards] = useState<TitleSummary[]>();
  // The scans that worked, folded while something else waits for a person. They stay so while that is tried again.
  const [folded, setFolded] = useState<{ paths: MediaPathStatus[]; films: number; shows: number }>();
  // Whether anything ran here, and whether an import did.
  const seen = useRef({ scan: false, import: false });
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
    if (fresh.length === 0) return;
    seen.current.scan = true;
    void work.run(() => Promise.all(fresh.map(scanFirst)));
  }, [starts.join("\n")]);
  const now = scans.status === "ready" ? (cards && !scans.value.quiet ? (over.current ?? scans.value) : scans.value) : undefined;
  const paths = now?.media_paths ?? [];
  const running = !!now?.run.running;
  const waits = !!now && importWaits(now.run);
  const error = props.error ?? now?.run.error;
  // Refused ones too; the import is shown only then.
  const ended = paths.every((one) => scanSucceeded(one) || (!one.scanning && one.refused));
  // A failed import that can be tried again keeps Next.
  const done = allScanned(paths, names) && !running && !waits && !(error && onImport);
  over.current = done ? now : undefined;
  if (now && (running || !ended)) seen.current.scan = true;
  if (running) seen.current.import = true;
  useEffect(() => {
    if (!done || cards) return;
    let here = true;
    const watched = seen.current.scan;
    // Dropped once late: a browser has few requests to one host at a time, and the page's next ones need them.
    const asking = new AbortController();
    const late = after(watched ? LATE_MS : LATE_OPENED_MS).then(() => asking.abort());
    const ready = cardsOnce({ pick: newest, lookUp: (card) => lookUp(card, asking.signal), drawn, late }).catch(() => []);
    void Promise.all([ready, watched && after(SEEN_MS)]).then(([picked]) => here && setCards(picked));
    return () => {
      here = false;
      asking.abort();
    };
  }, [done]);
  const stopped = !!now?.quiet && ended && !done && !folded;
  useEffect(() => {
    if (!stopped) return;
    const { films, shows } = now;
    const timer = setTimeout(() => setFolded({ paths: paths.filter(scanSucceeded), films, shows }), seen.current.scan ? SEEN_MS : 0);
    return () => clearTimeout(timer);
  }, [stopped]);
  const failed = [library, scans].find((one) => one.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (library.status !== "ready" || scans.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  if (paths.length === 0)
    return (
      <>
        <Empty title="No Media paths" />
        <StepButtons next={next} now={{ given: false }} onNext={() => undefined} skip={skip} />
      </>
    );
  if (!now || (done && !cards && !seen.current.scan)) return <Loading />;
  const { run, issues } = now;
  const { counts, compared, unseen } = run;
  const notFound = done && compared ? titlesNotFound(compared) : 0;
  const pause = () => after(ASK_MS);
  /** What went wrong is tried again. What that brings to this page is looked at before the next press. */
  const apply = async (): Promise<boolean> => {
    const { refused, first } = scansToAsk(paths);
    const ids = [...refused, ...first];
    if (ids.length > 0) {
      seen.current.scan = true;
      let since = "";
      const asked = await work.run(async () => {
        since = (await Promise.all([...refused.map(scan), ...first.map(scanFirst)])).map((one) => one.started_at).sort()[0] ?? "";
      });
      if (!asked) return false;
      const done = await readUntil(
        listsPaths,
        ({ media_paths }) => scannedSince(media_paths.filter((one) => ids.includes(one.media_path_id)), since),
        next.stands,
        pause,
      );
      if (!done || !allScanned(done.media_paths)) return false;
    }
    if (waits && !(await answer.current())) return false;
    if (error && onImport) await onImport();
    const read = await readUntil(loadImport, (state) => !state.running, next.stands, pause);
    announceChange();
    if (!read || read.error || importWaits(read)) return false;
    const { total } = await call<LibraryUnmatchedOutput>("library_unmatched", { limit: 1 });
    return total === 0;
  };
  const placed = (at: Parameters<typeof props.onPlaced>[0]) => props.onPlaced(at, entriesOf((saved ?? {}) as Record<string, unknown>));
  if (done && cards) {
    return (
      <>
        <div className="paths-step">
          <Ended paths={paths} films={now.films} shows={now.shows} cards={cards} />
          {error && <ErrorBox error={error} />}
          {notFound > 0 && <p className="trouble">Radarr and Sonarr have files of {wholeCountOf(notFound, "Title")} not found here</p>}
          <Outside paths={run.outside} />
        </div>
        {issues > 0 ? (
          <section aria-label={UNMATCHABLE_SHORT.not_imported}>
            <ListHead
              title={
                <>
                  {UNMATCHABLE_SHORT.not_imported} <span className="count">{issues}</span> <Help tip="import.issues" about={UNMATCHABLE_SHORT.not_imported} />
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
  // One refused since it was folded is out again.
  const still = folded?.paths.filter((one) => !paths.some((path) => path.media_path_id === one.media_path_id && path.refused)) ?? [];
  const moving = paths.filter((path) => !still.some((one) => one.media_path_id === path.media_path_id));
  const importing = ended && (running || (done && seen.current.import));
  return (
    <>
      <div className="paths-step">
        {folded && still.length > 0 && <Ended {...folded} paths={still} cards={[]} />}
        {(moving.length > 0 || importing) && (
          <Paths paths={moving} live={live}>
            {importing && (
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
      <StepButtons next={next} busy={running || (!ended && !work.error) || done} now={{ given: true, asking: checking }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}
