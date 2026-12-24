// The one Import screen: setup's Import step and the Library's Import tab.
import { useMemo, useRef, useState, type ReactNode } from "react";
import { MetadataLine } from "./attribution";
import { call, MAX_PAGE } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { Checkbox } from "./checkbox";
import { ColumnTable, Th, type Columns } from "./columns";
import { announceChange, Bar, Empty, ErrorBox, KindMark, Loading, Spinner, toOperationError, useAction, useChoices, useLoad } from "./common";
import { FieldError } from "./fields";
import { FileCopies } from "./file-copies";
import { keepChange } from "./file-keep";
import { Help } from "./help";
import { ImportMatchDialog } from "./import-match-dialog";
import { useMatches } from "./import-matches";
import { adoptInput, IMPORTABLE, ignoredPaths, importFilterOf, isTicked, needsMatch, noneUnticks, openTab, rowId, saysSeasons, seasonAsked, seasonAsks, shortPaths, unsureWords, waitingFirst, withImportFilter, withSeason, type Ask, type ImportFilter, type Match } from "./import-rows";
import type { LiveMessage } from "./live";
import { MoreOnScroll, TextFilter } from "./paged-list";
import { Link, redirect, useLocation } from "./router";
import { offersNewEpisodes } from "./scope";
import { Segment, Segmented } from "./segmented";
import { SettingLine } from "./setting-line";
import { TableRow } from "./table-row";
import type { FileAt, LibraryUnmatchedOutput, MediaPathUnmatched, Resolution, TaskAddOutput, TitleLookupOutput, Unmatchable } from "./types";
import { countOf, seasonLabel, sizeLabel, UNMATCHABLE_SHORT, WANTED_LABEL, shownError } from "./words";

const COLUMNS: Columns = { name: "import", widths: ["52px", null, "68px", "88px", "84px", "35%", "210px"] };
const PATH_COLUMNS: Columns = { name: "import-paths", widths: [null, "160px", "110px"] };
const LEFT_COLUMNS: Columns = { name: "import-left", widths: [null, "160px", "180px", "110px"] };
const DRAWN = 50;
/** With `removed`, which waits on nobody and so is no part of the default. */
const REASONS = Object.keys(UNMATCHABLE_SHORT) as Unmatchable[];

type Run = { done: number; total: number; path: string };

export const importChanged = (change: LiveMessage) =>
  change.kind === "event" && ["library_scanned", "library_adopted", "library_ignored", "library_unignored", "file_kept"].includes(change.event.name);

/** Every path the last scans listed, and those ignored. */
export async function everyListed(): Promise<{ rows: MediaPathUnmatched[]; ignored: LibraryUnmatchedOutput["ignored"] }> {
  const rows = new Map<string, MediaPathUnmatched>();
  let ignored: LibraryUnmatchedOutput["ignored"] = {};
  for (let offset: number | null = 0; offset !== null; ) {
    const page: LibraryUnmatchedOutput = await call<LibraryUnmatchedOutput>("library_unmatched", { reasons: REASONS, offset, limit: MAX_PAGE });
    page.items.forEach((row) => rows.set(rowId(row), row));
    ignored = page.ignored;
    offset = page.next_offset;
  }
  return { rows: [...rows.values()], ignored };
}

/**
 * `onDone`: setup's next step, once everything ticked is in. `also`: what waits for a match besides files, under the
 * Needs a match tab, and how many.
 */
export function ImportScreen({ onDone, also }: { onDone?: () => void; also?: { count: number; list: ReactNode } }) {
  const running = useRef(false);
  const listed = useLoad("library_unmatched:every", everyListed, (change) => !running.current && importChanged(change));
  const choices = useChoices();
  const profiles = choices.status === "ready" ? choices.value.profiles.map((one) => one.id) : [];
  const usual = choices.status === "ready" ? choices.value.new_want_profile_id : "";
  const { path, query } = useLocation();
  const { name } = importFilterOf(query);
  const filter = (next: Partial<ImportFilter>) => redirect(`${path}?${withImportFilter(query, next)}`);
  const [chosen, setChosen] = useState<ReadonlyMap<string, Match>>(new Map());
  const [picked, setPicked] = useState<ReadonlyMap<string, string>>(new Map());
  const [asks, setAsks] = useState<ReadonlyMap<string, Ask>>(new Map());
  const [ticks, setTicks] = useState<ReadonlyMap<string, boolean>>(new Map());
  // Why each row's import failed; undefined once a person chose again, so the row keeps its place.
  const [refused, setRefused] = useState<ReadonlyMap<string, string | undefined>>(new Map());
  const [open, setOpen] = useState<string>();
  const [changing, setChanging] = useState<MediaPathUnmatched>();
  const [drawn, setDrawn] = useState(DRAWN);
  const [run, setRun] = useState<Run>();
  const every = listed.status === "ready" ? listed.value.rows : [];
  const rows = useMemo(() => every.filter((row) => IMPORTABLE.includes(row.reason)), [every]);
  const left = useMemo(() => every.filter((row) => !IMPORTABLE.includes(row.reason)), [every]);
  const suggested = useMatches(rows);
  const shortPath = useMemo(() => shortPaths(rows), [rows]);

  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (listed.status !== "ready" || choices.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;

  const match = (row: MediaPathUnmatched) => chosen.get(rowId(row)) ?? suggested.of(row);
  const ticked = (row: MediaPathUnmatched) => isTicked(match(row), ticks.get(rowId(row)));
  const profile = (row: MediaPathUnmatched) => picked.get(rowId(row)) ?? usual;
  const tab = openTab(query, { all: rows.length, match: also?.count ?? 0, left: left.length });
  const typed = name.toLowerCase();
  const named = (row: { path: string }) => row.path.toLowerCase().includes(typed);
  const waiting = rows.filter((row) => needsMatch(match(row)));
  // Not while suggestions come in, so no row moves under the pointer. By the suggestion, so a row a person settles keeps its place.
  const ordered = suggested.left > 0 && !suggested.error ? rows : waitingFirst(rows, suggested.of, (row) => refused.has(rowId(row)));
  const shown = (tab === "match" ? ordered.filter((row) => needsMatch(match(row))) : ordered).filter(named);
  const taking = rows.filter(ticked);
  const ignored = ignoredPaths(listed.value);
  const busy = run !== undefined;
  const setAll = <T,>(map: ReadonlyMap<string, T>, of: MediaPathUnmatched[], value: T) => new Map([...map, ...of.map((row) => [rowId(row), value] as const)]);

  const start = async () => {
    const leaving = rows.filter((row) => !ticked(row));
    const failed = new Map<string, string>();
    running.current = true;
    const each = async (row: MediaPathUnmatched, work: () => Promise<unknown>) => {
      try {
        await work();
      } catch (error) {
        failed.set(rowId(row), shownError(toOperationError(error).message));
      }
    };
    for (const [done, row] of taking.entries()) {
      setRun({ done, total: taking.length, path: row.path });
      await each(row, () => call("library_adopt", adoptInput(row, match(row), profile(row), asks.get(rowId(row)))));
    }
    for (const row of leaving) {
      setRun({ done: taking.length, total: taking.length, path: row.path });
      await each(row, () => call("library_ignore", { media_path_id: row.media_path_id, path: row.path }));
    }
    running.current = false;
    setRun(undefined);
    setRefused(failed);
    filter({ tab: "all" });
    announceChange();
    if (failed.size === 0) onDone?.();
  };

  const tabs: [ImportFilter["tab"], string, number][] = [
    ["all", "To import", rows.length],
    ["match", "Needs a match", waiting.length + (also?.count ?? 0)],
    ["ignored", "Ignored", ignored.length],
    ["left", "Cannot import", left.length],
  ];
  return (
    <div className={onDone ? "import-screen fill-window" : "import-screen"}>
      <div className="toolbar">
        <TextFilter label="Filter by name" value={name} onChange={(next) => filter({ name: next })} />
        <Segmented label="Show">
          {tabs.map(([id, label, count]) => (
            <Segment key={id} on={tab === id} count={count} onClick={() => busy || filter({ tab: id })}>
              {label}
            </Segment>
          ))}
        </Segmented>
      </div>
      {suggested.error && (
        <ErrorBox error={suggested.error}>
          <ButtonSecondary onClick={suggested.again}>Try again</ButtonSecondary> {onDone && <ButtonSecondary onClick={onDone}>Skip</ButtonSecondary>}
        </ErrorBox>
      )}
      {tab === "ignored" ? (
        <div className="import-list">
          <Ignored paths={ignored.filter(named)} />
        </div>
      ) : tab === "left" ? (
        <div className="import-list">
          <Left rows={left.filter(named)} />
        </div>
      ) : (
        <>
          {rows.length === 0 && !(tab === "match" && also?.count) && <Empty title="Nothing to import" />}
          {rows.length > 0 && (
            <>
              <div className="import-band">
                {run ? (
                  <Progress label="Importing" done={run.done} total={run.total} />
                ) : (
                  <>
                    <span className="organizer-count">
                      <b>{taking.length}</b>/{rows.length}
                    </span>
                    <ButtonSecondary onClick={() => setTicks(setAll(ticks, shown.filter((row) => match(row).title), true))}>All</ButtonSecondary>
                    <ButtonSecondary onClick={() => setTicks(setAll(ticks, shown.filter((row) => noneUnticks(match(row))), false))}>None</ButtonSecondary>
                    {suggested.left > 0 && !suggested.error && <Progress label="Matching" done={rows.length - suggested.left} total={rows.length} />}
                    <select
                      className="import-bulk"
                      aria-label="Profile for every ticked row"
                      value=""
                      disabled={taking.length === 0}
                      onChange={(event) => setPicked(setAll(picked, taking, event.target.value))}
                    >
                      <option value="">Profile for {taking.length} ticked…</option>
                      {profiles.map((id) => (
                        <option key={id}>{id}</option>
                      ))}
                    </select>
                  </>
                )}
              </div>
              <div className="import-list">
                <ColumnTable columns={COLUMNS} className="stack import-table">
                  <thead>
                    <TableRow rowStyle="head">
                      <th aria-label="Import" />
                      <th>On disk</th>
                      <th className="num">Files</th>
                      <th className="num">Size</th>
                      <th>Res</th>
                      <Th tip="import.match">Match</Th>
                      <th>Profile</th>
                    </TableRow>
                  </thead>
                  <tbody>
                    {shown.slice(0, drawn).map((row) => {
                      const id = rowId(row);
                      return (
                        <Row
                          key={id}
                          row={row}
                          name={shortPath(row)}
                          match={match(row)}
                          on={ticked(row)}
                          busy={busy}
                          taking={run?.path === row.path}
                          refused={refused.get(id)}
                          open={open === id}
                          profile={profile(row)}
                          profiles={profiles}
                          ask={asks.get(id) ?? {}}
                          onAsk={(ask) => setAsks(new Map(asks).set(id, ask))}
                          onTick={(on) => setTicks(new Map(ticks).set(id, on))}
                          onOpen={() => setOpen(open === id ? undefined : id)}
                          onProfile={(profileId) => setPicked(new Map(picked).set(id, profileId))}
                          onChange={() => setChanging(row)}
                        />
                      );
                    })}
                  </tbody>
                </ColumnTable>
                {shown.length === 0 && <Empty title="Nothing matches" />}
                <MoreOnScroll
                  list={{ count: Math.min(drawn, shown.length), left: Math.max(0, shown.length - drawn), loading: false, more: () => setDrawn(drawn + DRAWN) }}
                />
              </div>
            </>
          )}
          {tab === "match" && also?.list}
          {(rows.length > 0 || onDone) && (
            <div className="actions import-actions">
              {rows.length === 0 ? (
                <ButtonPrimary onClick={onDone}>Next</ButtonPrimary>
              ) : (
                <ButtonPrimary disabled={busy || suggested.left > 0} onClick={() => void start()}>
                  {busy ? "Importing…" : taking.length === 0 ? "Import none" : `Import ${taking.length}`}
                </ButtonPrimary>
              )}
              {!busy && rows.length > taking.length && (
                <span className="tone-info">
                  {rows.length - taking.length} to ignore <Help tip="import.ignored" about="ignored" />
                </span>
              )}
            </div>
          )}
          {(rows.length > 0 || (tab === "match" && !!also?.count)) && <MetadataLine />}
        </>
      )}
      {changing && (
        <ImportMatchDialog
          row={changing}
          now={match(changing)}
          onClose={() => setChanging(undefined)}
          onChoose={(title, episode) => {
            const id = rowId(changing);
            setChosen(new Map(chosen).set(id, { sure: "picked", title, episode }));
            // Another show has other seasons.
            setAsks(new Map(asks).set(id, {}));
            if (refused.has(id)) setRefused(new Map(refused).set(id, undefined));
            setChanging(undefined);
          }}
        />
      )}
    </div>
  );
}

export function Progress({ label, done, total }: { label: string; done: number; total: number }) {
  return (
    <span className="import-progress" role="status" aria-label={`${label} ${done} of ${total}`}>
      <span className="tone-info">{label}</span>
      <span className="organizer-count">
        <b>{done}</b>/{total}
      </span>
      <Bar held={done / total} fetching={1 / total} />
    </span>
  );
}

const resolutionWords = (resolutions: Resolution[] = []) => (resolutions.length > 1 ? "Mixed" : (resolutions[0] ?? ""));

function OnDisk({ row, name, refused }: { row: MediaPathUnmatched; name: string; refused?: string }) {
  return (
    <span>
      <code>{name}</code>
      <span className="cell-note">
        {row.media_path_id}
        {row.reason !== "not_imported" && ` · ${UNMATCHABLE_SHORT[row.reason]}`}
      </span>
      {refused && <FieldError aside>{refused}</FieldError>}
    </span>
  );
}

function Row(props: {
  row: MediaPathUnmatched;
  name: string;
  match: Match;
  on: boolean;
  busy: boolean;
  taking: boolean;
  refused?: string;
  open: boolean;
  profile: string;
  profiles: string[];
  ask: Ask;
  onAsk: (ask: Ask) => void;
  onTick: (on: boolean) => void;
  onOpen: () => void;
  onProfile: (id: string) => void;
  onChange: () => void;
}) {
  const { row, match, on, busy } = props;
  const { found } = row;
  const path = props.name;
  const seasons = saysSeasons(row, match);
  return (
    <>
      <TableRow rowStyle={on ? "plain" : "off"} data-entry opens={!!seasons}>
        <td>
          {props.taking ? (
            <Spinner label={`Importing ${path}`} />
          ) : (
            <Checkbox type="inside-table-row" label={`Import ${path}`} on={on} disabled={!match.title || busy} onChange={props.onTick} />
          )}
        </td>
        <td>
          {seasons ? (
            <button type="button" className="season-open" aria-expanded={props.open} onClick={props.onOpen}>
              <span className="chevron" aria-hidden="true" />
              <OnDisk row={row} name={path} refused={props.refused} />
            </button>
          ) : (
            <OnDisk row={row} name={path} refused={props.refused} />
          )}
        </td>
        <td className="num" data-label="Files">
          {found?.files ?? 1}
        </td>
        <td className="num" data-label="Size">
          {found && sizeLabel(found.bytes)}
        </td>
        <td data-label="Res">{resolutionWords(found?.resolutions)}</td>
        <td data-label="Match">
          <span className="import-match">
            <Matched row={row} match={match} />
            <ButtonSecondary disabled={busy} label={`Match ${path}`} onClick={props.onChange}>
              {match.title ? "Change" : match.sure === "several" ? "Choose" : "Search"}
            </ButtonSecondary>
          </span>
        </td>
        <td data-label="Profile">
          <select aria-label={`Profile for ${path}`} value={props.profile} disabled={busy} onChange={(event) => props.onProfile(event.target.value)}>
            {props.profiles.map((id) => (
              <option key={id}>{id}</option>
            ))}
          </select>
        </td>
      </TableRow>
      {props.open && seasons && (
        <TableRow rowStyle="more">
          <td />
          <td colSpan={6}>
            <Seasons row={row} match={match} ask={props.ask} busy={busy} onAsk={props.onAsk} />
          </td>
        </TableRow>
      )}
    </>
  );
}

function Matched({ row, match }: { row: MediaPathUnmatched; match: Match }) {
  if (match.sure === undefined) return <span className="tone-info">Matching…</span>;
  if (match.sure === "several") return <span className="tone-attention">{countOf(match.several ?? 0, "match", "matches")}</span>;
  if (!match.title) return <span className="tone-attention">No match</span>;
  return (
    <span>
      <span className="tone-primary import-name">
        <KindMark kind={match.title.kind} /> {match.title.name} <span className="figure tone-info">{match.title.year}</span>
      </span>
      {match.sure === "no" && (
        <span className="cell-note">
          <span className="tone-attention">Unsure</span> · {unsureWords(row, match.title)}
        </span>
      )}
    </span>
  );
}

/** Which seasons the show is wanted in, and New episodes. Every season is known once it is looked up, and can be chosen from then. */
function Seasons({ row, match, ask, busy, onAsk }: { row: MediaPathUnmatched; match: Match; ask: Ask; busy: boolean; onAsk: (ask: Ask) => void }) {
  const ids = match.title?.ids;
  const whole = useLoad(
    `title_lookup:import:${JSON.stringify(ids)}`,
    () => (ids ? call<TitleLookupOutput>("title_lookup", { kind: "show", ids }) : Promise.resolve(undefined)),
    false,
  );
  const known = whole.status === "ready" ? whole.value : undefined;
  const seasons = seasonAsks(row, match, known);
  // A show asked for already keeps what it asks for.
  const asks = !known?.known?.want_state;
  return (
    <>
      <table>
        <thead>
          <TableRow rowStyle="head">
            {asks && <th>{WANTED_LABEL}</th>}
            <th>Season</th>
            <th>Aired</th>
            <th>On disk</th>
            <Th tip="import.missing">Missing</Th>
            <th className="num">Size</th>
            <th>Res</th>
          </TableRow>
        </thead>
        <tbody>
          {seasons.map((one) => {
            const { season, held, disk, out } = one;
            const name = seasonLabel(season);
            const wanted = seasonAsked(ask, one);
            const missing = asks && wanted && out !== undefined ? Math.max(0, out - held) : undefined;
            return (
              <TableRow key={season} rowStyle="plain">
                {asks && (
                  <td data-label={WANTED_LABEL}>
                    <Checkbox type="inside-table-row" label={`${name} wanted`} on={wanted} disabled={!known || busy} onChange={(on) => onAsk(withSeason(ask, seasons, one, on))} />
                  </td>
                )}
                <td>{name}</td>
                <td className="tone-info" data-label="Aired">
                  {one.year}
                </td>
                <td className={held > 0 ? undefined : "tone-info"} data-label="On disk">
                  {out === undefined ? held : `${held} of ${Math.max(out, held)}`}
                </td>
                <td className={missing ? "tone-attention" : "tone-info"} data-label="Missing">
                  {missing}
                </td>
                <td className="num" data-label="Size">
                  {disk && sizeLabel(disk.bytes)}
                </td>
                <td data-label="Res">{resolutionWords(disk?.resolutions)}</td>
              </TableRow>
            );
          })}
        </tbody>
      </table>
      {whole.status === "loading" && <Loading />}
      {whole.status === "failed" && <ErrorBox error={whole.error} />}
      {asks && match.title && offersNewEpisodes(known?.title.status) && (
        <SettingLine
          label={
            <>
              New episodes <Help about="New episodes" tip="title.new_episodes" />
            </>
          }
        >
          <Checkbox type="switch" label="New episodes" on={ask.newEpisodes ?? true} disabled={busy} onChange={(newEpisodes) => onAsk({ ...ask, newEpisodes })} />
        </SettingLine>
      )}
    </>
  );
}

function Ignored({ paths }: { paths: { media_path_id: string; path: string }[] }) {
  if (paths.length === 0) return <Empty title="Nothing ignored" />;
  return (
    <PathTable>
      {paths.map((one) => (
        <PathRow key={rowId(one)} {...one}>
          <Undoable label="Restore" path={one.path} work={() => call("library_ignore", { ...one, undo: true })} />
        </PathRow>
      ))}
    </PathTable>
  );
}

/** What cannot be a film or show as it lies, with why. */
function Left({ rows }: { rows: MediaPathUnmatched[] }) {
  const [open, setOpen] = useState<string>();
  if (rows.length === 0) return <Empty title="No files here" />;
  return (
    <PathTable reasons>
      {rows.map((row) => {
        const id = rowId(row);
        const { media_path_id, path, files = [] } = row;
        const word = UNMATCHABLE_SHORT[row.reason];
        const reason = row.title_id ? (
          <Link to={`/titles/${row.title_id}`}>{word}</Link>
        ) : files.length > 1 ? (
          <button type="button" className="link" aria-expanded={open === id} onClick={() => setOpen(open === id ? undefined : id)}>
            {word}
          </button>
        ) : (
          word
        );
        return (
          <PathRow key={id} media_path_id={media_path_id} path={path} reason={reason} more={open === id && <Copies files={files} />}>
            <Undoable label="Ignore" path={path} work={() => call("library_ignore", { media_path_id, path })} />
          </PathRow>
        );
      })}
    </PathTable>
  );
}

function PathTable({ reasons, children }: { reasons?: boolean; children: ReactNode }) {
  return (
    <ColumnTable columns={reasons ? LEFT_COLUMNS : PATH_COLUMNS} className="stack import-table">
      <thead>
        <TableRow rowStyle="head">
          <th>On disk</th>
          <th>Media path</th>
          {reasons && <th>Reason</th>}
          <th />
        </TableRow>
      </thead>
      <tbody>{children}</tbody>
    </ColumnTable>
  );
}

function PathRow(props: { media_path_id: string; path: string; reason?: ReactNode; more?: ReactNode; children: ReactNode }) {
  return (
    <>
      <TableRow rowStyle="plain" opens={!!props.reason}>
        <td>
          <code>{props.path}</code>
        </td>
        <td data-label="Media path">{props.media_path_id}</td>
        {props.reason && <td data-label="Reason">{props.reason}</td>}
        <td className="row-actions">{props.children}</td>
      </TableRow>
      {props.more && (
        <TableRow rowStyle="more">
          <td colSpan={4}>{props.more}</td>
        </TableRow>
      )}
    </>
  );
}

function Undoable({ label, path, work }: { label: string; path: string; work: () => Promise<unknown> }) {
  const action = useAction();
  return (
    <>
      <ButtonSecondary label={`${label} ${path}`} disabled={action.pending} onClick={() => void action.run(work)}>
        {label}
      </ButtonSecondary>
      {action.error && <FieldError aside>{shownError(action.error.message)}</FieldError>}
    </>
  );
}

/** A video beside a film's or episode's file: both files, and Keep this queues the one kept as a Task. */
function Copies({ files }: { files: NonNullable<MediaPathUnmatched["files"]> }) {
  const [kept, setKept] = useState<FileAt>();
  const keep = useAction();
  const choose = (at: FileAt) => {
    setKept(at);
    void keep.run(async () => {
      const answer = await call<TaskAddOutput>("task_add", { changes: [keepChange(files, at)] });
      const refused = answer.items[0]?.refused;
      if (refused) throw new Error(refused);
    });
  };
  return (
    <>
      <FileCopies
        files={files}
        kept={kept}
        onKeep={(one) => choose({ media_path_id: one.media_path_id, path: one.path })}
        disabled={keep.pending || (!!kept && !keep.error)}
      />
      {keep.error && <ErrorBox error={keep.error} />}
    </>
  );
}
