// Setup's Scan step: each Media path's scan and the import from Radarr and Sonarr in one table, then what is left on disk to import.
import { Fragment, useRef, useState, type ComponentProps } from "react";
import type { OperationError } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Loading, Spinner, useAction, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { Help } from "../help";
import { IMPORTABLE } from "../import-rows";
import { ImportScreen, Progress, everyListed, importChanged } from "../import-screen";
import { imported, importWaits } from "../onboarding";
import { ListHead } from "../page-head";
import { libraryWithout } from "../placement-rules";
import { ScanButton, refusalLabel, refusalWords } from "../scan";
import { saveSettings } from "../settings-save";
import { allScanned, missingHere, muchMore, scanSucceeded, type SavedPath } from "../setup-arr";
import { TableRow } from "../table-row";
import type { ImportCounts, ImportGetOutput, MediaPathCompared, MediaPathStatus, OnlyHere, SkipReason } from "../types";
import { SCANNED_LABEL, countOf, nameAndYear } from "../words";
import { Facts, importRunChanged, loadImport, type Fact } from "./ImportStep";
import { entriesOf } from "./MediaPathsStep";
import { RemovePath } from "./SettingsBlocks";
import { UnseenFolders } from "./UnseenFolders";

const COLUMNS: Columns = { name: "setup-scan", widths: [null, "64px", "96px", "112px", "100px", "100px", "120px", "140px", "48px"] };
const ALONE: Columns = { name: "setup-scan-alone", widths: [null, "110px", "140px", "130px", "200px", "60px"] };
const OUTSIDE = "Outside every Media path";
const CAUSE: Record<OnlyHere, string> = { not_found: "Not on disk", not_theirs: "Imported from disk" };

const whole = (n: number) => n.toLocaleString("en-US");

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

/** One row's numbers; undefined is not known yet, and leaves its cell empty. */
type Counts = { files?: number; theirs?: number; toImport?: number; missing?: number; there?: number };

function CountCells({ of, theirs, strong }: { of: Counts; theirs: boolean; strong?: boolean }) {
  const cell = (label: string, n: number | undefined) => (
    <td className="num" data-label={label}>
      {n !== undefined && (strong ? <b>{whole(n)}</b> : whole(n))}
    </td>
  );
  const { missing, there } = of;
  const more = missing === undefined || there === undefined ? undefined : missing - there;
  return (
    <>
      {cell("Files", of.files)}
      {theirs && cell("In Radarr and Sonarr", of.theirs)}
      {cell("To import", of.toImport)}
      {cell("Missing", missing)}
      {theirs && cell("Missing in Radarr and Sonarr", there)}
      {theirs && (
        <td className={`num ${muchMore(missing ?? 0, there ?? 0) ? "tone-attention" : "tone-info"}`} data-label="Difference">
          {more !== undefined && (more > 0 ? `+${whole(more)}` : "0")}
        </td>
      )}
    </>
  );
}

function OnlyHereTable({ row }: { row: MediaPathCompared }) {
  return (
    <>
      <table className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>Only missing here</th>
            <th>Reason</th>
            <th>Path</th>
          </TableRow>
        </thead>
        <tbody>
          {row.only_here.map((one) => (
            <TableRow key={one.title_id + one.cause} rowStyle="plain">
              <td>{nameAndYear(one.name, one.year)}</td>
              <td data-label="Only missing here">{countOf(one.parts, one.kind === "film" ? "film" : "episode")}</td>
              <td data-label="Reason">{CAUSE[one.cause]}</td>
              <td data-label="Path">{one.path && <code>{one.path}</code>}</td>
            </TableRow>
          ))}
        </tbody>
      </table>
      {row.only_here_titles > row.only_here.length && <p className="tone-info">{whole(row.only_here_titles - row.only_here.length)} more</p>}
    </>
  );
}

function ScanState({ path }: { path: MediaPathStatus }) {
  return (
    <span className="import-state">
      {path.scanning ? (
        <>
          <Spinner /> Scanning
        </>
      ) : path.refused ? (
        <>
          <span className="tone-error">
            {refusalLabel(path.refused)} <Help text={refusalWords(path.refused)} about={refusalLabel(path.refused)} />
          </span>
          <ScanButton mediaPath={path.media_path_id} />
        </>
      ) : scanSucceeded(path) ? (
        SCANNED_LABEL
      ) : (
        <span className="tone-info">Queued</span>
      )}
    </span>
  );
}

/**
 * `names`: the Media paths just saved, waited for until they are listed. `given`: a Radarr or Sonarr is set, so its
 * columns are there from the start. `onImport`: imports again, while the page has the addresses and keys.
 */
export function ScanStep(props: {
  names: string[];
  given: boolean;
  onRemoved: (id: string) => void;
  onPlaced: (placed: Parameters<ComponentProps<typeof UnseenFolders>["onPlaced"]>[0], saved: SavedPath[]) => void;
  error?: OperationError;
  onImport?: () => Promise<void>;
  onNext: () => void;
  onBack: () => void;
}) {
  const { names, onImport, onNext, onBack } = props;
  const library = useLibraryConfig();
  const media = useMediaPaths();
  // Taking in what is ticked reads nothing again until its end, so the page does not move under it.
  const taking = useRef(false);
  const importing = useRef(false);
  // A Want matched, a file found or a scan ended moves the counts. An import says so itself, every few Titles.
  const run = useLoad("import_get", loadImport, (change) => !taking.current && (importRunChanged(change) || (change.kind === "event" && !importing.current)));
  const listed = useLoad("library_unmatched:every", everyListed, (change) => !taking.current && importChanged(change));
  const [open, setOpen] = useState<string>();
  const again = useAction();
  const failed = [library, media, run, listed].find((one) => one.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (library.status !== "ready" || media.status !== "ready" || run.status !== "ready" || listed.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  const item = (saved ?? {}) as Record<string, unknown>;
  const paths = media.value.media_paths;
  const { running, counts, compared, unseen } = run.value;
  importing.current = running;
  const waits = importWaits(run.value);
  const waiting = listed.value.rows.filter((row) => IMPORTABLE.includes(row.reason));
  const busy = running || again.pending;
  // Radarr's and Sonarr's keys are gone once the page is opened again; their import is not.
  const theirs = props.given || running || waits || imported(run.value) || run.value.finished_at !== null;
  const scanned = allScanned(paths, names);
  // Until the import ends, its own files are among those waiting.
  const settled = !busy && !waits;
  // What is missing is known once every scan and the import ended.
  const known = compared && scanned && settled ? compared : undefined;
  const numbers = (id: string | null, path?: MediaPathStatus): Counts => {
    const row = compared?.media_paths.find((one) => one.media_path_id === id);
    const done = path && scanSucceeded(path);
    return {
      files: done ? (path.last_scan?.files ?? path.held.files) : undefined,
      theirs: compared?.read ? (row?.theirs ?? 0) : undefined,
      toImport: done && settled ? waiting.filter((one) => one.media_path_id === id).length : undefined,
      missing: known && (row?.missing ?? 0),
      there: known?.read ? (row?.missing_there ?? 0) : undefined,
    };
  };
  const sum = known && missingHere(known);
  const everything: Counts = {
    files: scanned ? paths.reduce((total, path) => total + (numbers(path.media_path_id, path).files ?? 0), 0) : undefined,
    theirs: compared?.read ? compared.media_paths.reduce((total, row) => total + row.theirs, 0) : undefined,
    toImport: scanned && settled ? waiting.length : undefined,
    missing: sum?.missing,
    there: known?.read ? sum?.there : undefined,
  };
  const remove = async (id: string, defaults: Record<string, string>) => {
    await saveSettings({ config: [{ kind: "library", id: "library", item: libraryWithout(item, id, defaults), was: saved }] });
    props.onRemoved(id);
  };
  const error = props.error ?? run.value.error;
  const outside = known?.media_paths.find((row) => row.media_path_id === null);
  const onDisk = scanned && settled && waiting.length > 0;
  const change = (taking: boolean) => (
    <ButtonSecondary disabled={taking || busy || paths.some((one) => !scanSucceeded(one) && !one.refused)} onClick={onBack}>
      Change paths
    </ButtonSecondary>
  );
  const row = (id: string | null, path?: MediaPathStatus) => {
    const name = id ?? OUTSIDE;
    const only = known?.media_paths.find((one) => one.media_path_id === id && one.only_here.length > 0);
    const label = (
      <span>
        {name}
        {path && (
          <span className="cell-note">
            <code>{path.path}</code>
          </span>
        )}
      </span>
    );
    return (
      <Fragment key={name}>
        <TableRow rowStyle="plain" opens={!!only}>
          <td>
            {only ? (
              <button type="button" className="season-open" aria-expanded={open === name} onClick={() => setOpen(open === name ? undefined : name)}>
                <span className="chevron" aria-hidden="true" />
                {label}
              </button>
            ) : (
              label
            )}
          </td>
          <CountCells of={numbers(id, path)} theirs={theirs} />
          <td data-label="State">{path && <ScanState path={path} />}</td>
          <td className="row-actions">
            {path && (
              <RemovePath
                id={path.media_path_id}
                named=""
                others={entriesOf(item).filter((other) => other.id !== id)}
                defaultOf={path.default_for}
                status={path}
                onRemove={(defaults) => remove(path.media_path_id, defaults)}
              />
            )}
          </td>
        </TableRow>
        {only && open === name && (
          <TableRow rowStyle="more">
            <td colSpan={theirs ? COLUMNS.widths.length : ALONE.widths.length}>
              <OnlyHereTable row={only} />
            </td>
          </TableRow>
        )}
      </Fragment>
    );
  };
  return (
    <>
      <div className="paths-step">
        {running && (
          <div className="import-band">
            <Progress label="Importing" done={counts.done} total={Math.max(1, counts.films + counts.shows)} />
          </div>
        )}
        <ColumnTable columns={theirs ? COLUMNS : ALONE} className="stack import-table scan-table">
          <thead>
            <TableRow rowStyle="head">
              <th>Media path</th>
              <th className="num">Files</th>
              {theirs && <th className="num">In Radarr and Sonarr</th>}
              <Th tip="import.to_import" className="num">
                To import
              </Th>
              <Th tip="setup.missing" className="num">
                Missing
              </Th>
              {theirs && <th className="num">Missing in Radarr and Sonarr</th>}
              {theirs && (
                <Th tip="setup.difference" className="num">
                  Difference
                </Th>
              )}
              <th>State</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            <TableRow rowStyle="plain">
              <td>
                <b>Everything</b>
              </td>
              <CountCells of={everything} theirs={theirs} strong />
              <td />
              <td />
            </TableRow>
            {paths.map((path) => row(path.media_path_id, path))}
            {outside && row(null)}
          </tbody>
        </ColumnTable>
        <UnseenFolders unseen={unseen} onPlaced={(placed) => props.onPlaced(placed, entriesOf(item))} />
        {error && <ErrorBox error={error}>{onImport && <ButtonSecondary onClick={() => void again.run(onImport)}>Import again</ButtonSecondary>}</ErrorBox>}
        {again.error && <ErrorBox error={again.error} />}
        {!!sum?.notFound && <p className="trouble">Radarr and Sonarr have {countOf(sum.notFound, "file")} not found here</p>}
        {!!known?.not_matched && <p>{countOf(known.not_matched, "Want")} not looked up yet</p>}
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
