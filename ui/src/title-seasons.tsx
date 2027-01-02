// A show's seasons, one to a line: each wanted whole or not, drafted until Save (title-draft.ts).
import { Fragment, useState, type ReactNode } from "react";
import { ButtonSecondary } from "./button";
import { CancelDownload } from "./cancel-download";
import { hasOwnKeep, isSeasonKept, seasonMark } from "./cleanup-state";
import { ErrorBox, Loading, PartPill, ReleaseName, StatePill } from "./common";
import { FieldError } from "./fields";
import { Checkbox } from "./checkbox";
import { Help } from "./help";
import { fetching } from "./live-downloads";
import { liveDownload, useNow } from "./live";
import { WantFileAgain } from "./pages/Warnings";
import { inShadow } from "./nav";
import { Link } from "./router";
import { TableRow } from "./table-row";
import { partlyWanted, seasonDeleted, seasonNote, seasonSelected, seasonUndone, seasonWanted, type EditKey, type TitleEdits } from "./title-draft";
import { SearchButton, titleAt, useSearch, useSearchPlan } from "./title-head";
import { partsOf, useSeasonRead } from "./title-pick";
import { originOf, originWords } from "./title-side";
import { useNames, type Names } from "./tracker-names";
import { useKeep } from "./use-keep";
import { useMode } from "./use-mode";
import { STATES } from "./states";
import { deleteOff, seasonPickOff, seasonSearchOff } from "./want-actions";
import type { DatedPart, DownloadProgress, Job, SaveLooks, TitleFile, TitleReadOutput, TitleSeason, Warning } from "./types";
import {
  GONE_LABEL,
  KEEP_FIRST,
  KEEP_WANTS,
  KEPT_FROM_CLEANUP,
  NOT_FOUND,
  RELEASE_CHOICE_LABEL,
  UNCHECKED_WORD,
  UNSURE_LABEL,
  WANTED_LABEL,
  dayLabel,
  deletionWords,
  downloadsLabel,
  episodeCode,
  episodeName,
  headerLabels,
  heldHdrLabel,
  inClientWords,
  jobWord,
  momentLabel,
  newestFirst,
  pillClass,
  seasonLabel,
  seasonRuns,
  shortQuality,
  sizeLabel,
  trackLines,
  undated,
} from "./words";

type Shared = {
  got: TitleReadOutput;
  /** Each Part's Warning of a file that never finished, answered by wanting it again. */
  again: Map<string, Warning>;
};

type TableProps = Shared & {
  /** The drafted one too. */
  profileId: string | null;
  edits: TitleEdits;
  /** What they would have it look for (`useLooks`). */
  looks: SaveLooks | null | undefined;
  refused: Partial<Record<EditKey, string>>;
  wantable: boolean;
  onEdits: (edits: TitleEdits) => void;
  onPick: (season: number) => void;
};

export function SeasonTable(props: TableProps) {
  return (
    <table className={props.got.cleanup?.length ? "seasons up-for-cleanup" : "seasons"}>
      <thead>
        <TableRow rowStyle="head">
          <th>
            {WANTED_LABEL} <Help tip="season.wanted" about={WANTED_LABEL} />
          </th>
          <th>Season</th>
          <th>Aired</th>
          <th>{STATES.available.word}</th>
          <th className="num">Size</th>
          <th aria-label="Actions" />
        </TableRow>
      </thead>
      <tbody>
        {newestFirst(props.got.seasons).map((group) => (
          <SeasonRow key={group.season ?? "none"} group={group} {...props} />
        ))}
      </tbody>
    </table>
  );
}

function SeasonRow(props: TableProps & { group: TitleSeason }) {
  const { group, got, edits, looks, profileId, refused, wantable, onEdits, onPick, again } = props;
  const [open, setOpen] = useState(false);
  const { season } = group;
  const name = season === null ? "Episodes" : seasonLabel(season);
  const inside = name.toLowerCase();
  const edit = season === null ? undefined : edits.seasons?.[season];
  const wanted = season !== null && seasonWanted(got, edits, season);
  const partly = edit?.wanted === undefined && !edit?.release ? partlyWanted(group) : undefined;
  const { title } = got;
  const planned = useSearchPlan(title);
  const mark = seasonMark(got, season);
  const at = { ...titleAt(got, planned.status === "ready" ? planned.value : undefined), marked: !!mark };
  const now = useNow();
  const parts = group.parts ?? [];
  const search = useSearch(title, got.want?.state, group.wanted && parts.some((part) => at.planned.includes(part.id)), season ?? undefined);
  const mode = useMode();
  // With no file there is nothing to delete.
  const deletion = group.parts_available > 0 ? mark : undefined;
  const keep = useKeep(title, season);
  const running = seasonRuns(got.jobs.map((job) => ({ ...job, download: job.download && liveDownload(job.download) })), parts);
  const undo = () => onEdits(seasonUndone(edits, group));
  const error = season === null ? undefined : refused[`season.${season}`];
  return (
    <>
      <TableRow rowStyle={edit && error ? "invalid" : edit ? "changed" : deletion ? "finding" : "plain"} opens>
        <td>
          {season !== null && (
            <Checkbox type="inside-table-row" label={`${name} wanted`} on={wanted} disabled={!wantable || !!mark} title={mark && KEEP_WANTS} onChange={(on) => onEdits(seasonSelected(got, edits, group, on))} />
          )}
        </td>
        <td>
          <button type="button" className="season-open" aria-expanded={open} onClick={() => setOpen(!open)}>
            <span className="chevron" aria-hidden="true" />
            <span>
              {name}
              {partly && <span className="type-small tone-info">{partly}</span>}
              {edit && <span className="type-small tone-pending">{seasonNote(group, edit, profileId !== null, looks, edits.locked ?? title.locked)}</span>}
            </span>
          </button>
          {search.error && <ErrorBox error={search.error} />}
          {((edit && error) ?? keep.refused) && <FieldError aside>{(edit && error) ?? keep.refused}</FieldError>}
        </td>
        <td className="tone-info">{season !== 0 && group.first_out_date?.slice(0, 4)}</td>
        <td className={group.parts_available > 0 ? undefined : "tone-info"}>
          <div className={deletion ? "season-held" : undefined}>
            <span>
              {group.parts_available} of {group.parts_out_all || group.parts_total}
            </span>
            {running && <StatePill state={running.state} label={running.label} />}
            {/* In free room, so the row holds still (rule 34). */}
            <span className="type-small tone-info" role="status">
              {!running && search.nothing}
            </span>
            {deletion && (
              <span className="season-mark">
                <span className="type-small tone-attention">{deletionWords(deletion, now)}</span>
                {hasOwnKeep(got, season) && <ButtonSecondary {...keep.button}>Keep</ButtonSecondary>}
              </span>
            )}
            {group.parts_available > 0 && isSeasonKept(got, season) && <span className="season-mark type-small tone-info">{KEPT_FROM_CLEANUP}</span>}
          </div>
        </td>
        <td className="num">{group.bytes > 0 && sizeLabel(group.bytes)}</td>
        <td>
          {season !== null && (
            <div className="season-actions">
              <SearchButton label={`Search ${inside}`} off={seasonSearchOff(at, group, edit !== undefined, now)} waits={search.pending} onClick={search.run}>
                Search
              </SearchButton>
              <ButtonSecondary label={edit?.release ? `Undo ${inside}` : `${RELEASE_CHOICE_LABEL.pick} for ${inside}`} off={edit?.release ? undefined : seasonPickOff(at, group, now)} onClick={edit?.release ? undo : () => onPick(season)}>
                <OrUndo changed={!!edit?.release}>{RELEASE_CHOICE_LABEL.pick}…</OrUndo>
              </ButtonSecondary>
              <ButtonSecondary label={`${edit?.delete ? "Undo" : "Delete"} ${inside}`} off={deleteOff(group, mode !== undefined && inShadow(mode))} onClick={edit?.delete ? undo : () => onEdits(seasonDeleted(got, edits, group))}>
                <OrUndo changed={!!edit?.delete}>Delete…</OrUndo>
              </ButtonSecondary>
            </div>
          )}
        </td>
      </TableRow>
      {/* Saved, but for files that stayed: they need the width. */}
      {!edit && error && (
        <TableRow rowStyle="plain">
          <td />
          <td colSpan={5}>
            <FieldError aside>{error}</FieldError>
          </td>
        </TableRow>
      )}
      {open &&
        (group.parts ? (
          <Episodes parts={group.parts} files={got.media_files} got={got} again={again} />
        ) : (
          season !== null && <SeasonParts season={season} got={got} again={again} />
        ))}
    </>
  );
}

/** Undo in a pressed button's place, at its width. */
const OrUndo = ({ changed, children }: { changed: boolean; children: ReactNode }) => (
  <span className="saving-button">
    <span className={changed ? "off" : undefined}>{children}</span>
    <span className={changed ? undefined : "off"}>Undo</span>
  </span>
);

/** A season `title_read` served without its Parts: read once it opens. */
function SeasonParts({ season, ...rest }: Shared & { season: number }) {
  const loaded = useSeasonRead(rest.got.title.id, season);
  if (loaded.status !== "ready") {
    return (
      <TableRow rowStyle="plain">
        <td colSpan={6}>{loaded.status === "failed" ? <ErrorBox error={loaded.error} /> : <Loading />}</td>
      </TableRow>
    );
  }
  return <Episodes {...rest} parts={partsOf(loaded.value, season)} files={loaded.value?.media_files ?? []} />;
}

function Episodes({ parts, files, got, again }: Shared & { parts: DatedPart[]; files: TitleFile[] }) {
  const names = useNames();
  const gone = new Map(got.file_gone.flatMap((warning) => warning.parts.map((part) => [part.id, warning.id] as const)));
  const jobs = new Map(got.jobs.map((job) => [job.id, job] as const));
  const canceling = new Set<string>();
  const upgradeOf = (part: DatedPart) => {
    const job = jobs.get(got.upgrades.find((one) => one.part_id === part.id)?.job_id ?? "");
    // A Shadow choice shows only on Compare: the Part reads as it would without it.
    // A held one reads In Library until a better file comes down.
    return job?.shadowed_at || job?.stage === "search" || job?.stage === "decide" ? undefined : job;
  };
  return [...parts]
    .sort((a, b) => (b.number ?? 0) - (a.number ?? 0))
    .map((part) => {
      const its = files.filter((file) => file.part_id === part.id);
      const download = got.downloads.find((one) => one.part_ids.includes(part.id));
      const upgrade = upgradeOf(part);
      const date = part.release_dates.air ?? part.out_date;
      const warning = again.get(part.id);
      const code = episodeCode(part.season, part.number);
      // One Cancel to a Download, on the first of its episodes here.
      const running = got.jobs.find((one) => (download ? one.client_download_id === download.client_download_id : fetching(one) && one.part_ids.includes(part.id)));
      const job = running && !canceling.has(running.id) ? running : undefined;
      if (job) canceling.add(job.id);
      return (
        <TableRow rowStyle={part.state === "skipped" && its.length === 0 ? "episode-off" : "episode"} key={part.id}>
          <td />
          <td>
            <div className="episode-name">
              <span className="tone-info figure">{part.number === null ? "" : `E${String(part.number).padStart(2, "0")}`}</span>
              <span>{part.name !== null && undated(episodeName(part.name))}</span>
            </div>
          </td>
          <td className="tone-info">{date && dayLabel(date)}</td>
          <td>
            <PartWord part={its.length > 0 && part.state === "searching" ? { ...part, state: "available", choosing: false } : part} download={download} gone={gone.get(part.id)} upgrade={upgrade} />
            {its.map((file) => (
              <Fragment key={file.id}>
                {file.unchecked && <span className="tone-info">{UNCHECKED_WORD[file.unchecked]}</span>}
                {file.not_found && <span className="tone-error">{NOT_FOUND}</span>}
                {/* Beside a running upgrade it would read as what that one brings. */}
                {!upgrade && <span className="tone-info held-quality">{shortQuality(file.quality, file.revision)}</span>}
                <Help details text={fileHover(file, names).map((line, at) => <div key={at}>{line}</div>)} about={code} />
              </Fragment>
            ))}
            {upgrade?.release_name && <ReleaseName name={upgrade.release_name} className="muted" />}
            {warning && <WantFileAgain warning={warning} about={code} off={seasonMark(got, part.season) && { text: KEEP_FIRST }} />}
          </td>
          <td className="num">{its.length > 0 ? sizeLabel(its.reduce((sum, file) => sum + file.bytes, 0)) : download && <InClient download={download} />}</td>
          <td>
            {job && <CancelDownload jobId={job.id} titleId={got.title.id} download={download && liveDownload(download)} />}
          </td>
        </TableRow>
      );
    });
}

/** Gone, opening the Warning, while its file is gone and nobody wants it again; a held Part's running upgrade in its stead; Unsure beside Missing. */
function PartWord({ part, download, gone, upgrade }: { part: DatedPart; download?: DownloadProgress; gone?: string; upgrade?: Job }) {
  useNow();
  if (upgrade) {
    const running = upgrade.download && liveDownload(upgrade.download);
    return <StatePill state={jobWord(upgrade, running)} label={upgrade.stage === "fetch" && running ? downloadsLabel([running]) : undefined} />;
  }
  if (gone && part.state === "skipped") {
    return (
      <Link to={`/settings/warnings/${gone}`} className="pill pill-trouble">
        {GONE_LABEL}
      </Link>
    );
  }
  return (
    <>
      <PartPill part={part} download={part.state === "downloading" ? download : undefined} />
      {part.unsure && part.state === "missing" && <span className={pillClass("off")}>{UNSURE_LABEL}</span>}
    </>
  );
}

/** An episode's share of a Download, whose bar is in the Download line. */
function InClient({ download }: { download: DownloadProgress }) {
  useNow();
  return <span>{inClientWords(liveDownload(download))}</span>;
}

/** An episode file's facts behind its details mark, a line each: where it is, what its headers say, when it came in, and the Release it was placed from. */
function fileHover(file: TitleFile, names: Names): string[] {
  const { runtime, picture } = headerLabels(file);
  const upgrade = file.wants_better ? "Upgrade" : undefined;
  const facts = [file.path, runtime, picture, heldHdrLabel(file), momentLabel(file.added_at, Date.now()), upgrade].filter(Boolean).join(" · ");
  const from = originOf(file);
  const origin = from && [from.release_name, originWords(file, names.tracker)].filter(Boolean).join(" · ");
  return [facts, origin, ...trackLines(file.tracks).map(({ kind, line }) => `${kind} ${line}`)].filter((line): line is string => !!line);
}
