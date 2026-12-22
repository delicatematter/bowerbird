// A show's seasons, one to a line: each wanted whole or not, drafted until Save (title-draft.ts).
import { Fragment, useState } from "react";
import { ButtonSecondary } from "./button";
import { CancelDownload } from "./cancel-download";
import { ErrorBox, Loading, PartPill, ReleaseName } from "./common";
import { FieldError } from "./fields";
import { Help } from "./help";
import { liveDownload, useNow } from "./live";
import { WantFileAgain } from "./pages/Warnings";
import { Link } from "./router";
import { heldSizes } from "./size-scale";
import { SliderOf } from "./size-slider";
import { seasonEdited, seasonFiles, seasonNote, seasonSelected, seasonWanted, type EditKey, type TitleEdits } from "./title-draft";
import { partsOf, useSeasonRead } from "./title-pick";
import { originOf, originWords } from "./title-side";
import { useNames, type Names } from "./tracker-names";
import type { DatedPart, DownloadProgress, Job, TitleFile, TitleGetOutput, TitleSeason, Warning } from "./types";
import {
  GONE_LABEL,
  NOT_FOUND,
  PART_STATE_LABEL,
  RELEASE_CHOICE_LABEL,
  UNCHECKED_WORD,
  UNSURE_LABEL,
  WANTED_LABEL,
  dayLabel,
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
  sizeLabel,
  trackLines,
  undated,
} from "./words";

type Shared = {
  got: TitleGetOutput;
  /** The Profile its sliders are drawn by: a drafted one too. */
  profileId: string | null;
  /** The largest episode held, by which every slider is scaled. */
  most: number;
  /** Each Part's Warning of a file that never finished, answered by wanting it again. */
  again: Map<string, Warning>;
};

type TableProps = Shared & {
  edits: TitleEdits;
  refused: Partial<Record<EditKey, string>>;
  wantable: boolean;
  onEdits: (edits: TitleEdits) => void;
  onPick: (season: number) => void;
};

export function SeasonTable(shared: Omit<TableProps, "most">) {
  const props = { ...shared, most: Math.max(0, ...heldSizes(shared.got.media_files).map((one) => one.bytes)) };
  return (
    <table className="seasons">
      <thead>
        <tr>
          <th>{WANTED_LABEL}</th>
          <th>Season</th>
          <th>Aired</th>
          <th>{PART_STATE_LABEL.available}</th>
          <th className="num">Size</th>
          <th>To target</th>
          <th aria-label="Release" />
        </tr>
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
  const { group, got, edits, profileId, most, refused, wantable, onEdits, onPick, again } = props;
  const [open, setOpen] = useState(false);
  const { season } = group;
  const name = season === null ? "Episodes" : seasonLabel(season);
  const edit = season === null ? undefined : edits.seasons?.[season];
  const wanted = season !== null && seasonWanted(got, edits, season);
  const error = season === null ? undefined : refused[`season.${season}`];
  return (
    <>
      <tr className={edit ? "changed" : undefined}>
        <td>
          {season !== null && (
            <input type="checkbox" aria-label={`${name} wanted`} checked={wanted} disabled={!wantable} onChange={(event) => onEdits(seasonSelected(got, edits, group, event.target.checked))} />
          )}
        </td>
        <td>
          <button type="button" className="season-open" aria-expanded={open} onClick={() => setOpen(!open)}>
            <span className="chevron" aria-hidden="true" />
            <span>
              {name}
              {edit && <span className="type-small tone-pending">{seasonNote(group, edit, profileId !== null)}</span>}
            </span>
          </button>
          {error && <FieldError aside>{error}</FieldError>}
        </td>
        <td className="tone-info">{season !== 0 && group.first_out_date?.slice(0, 4)}</td>
        <td className={group.parts_available > 0 ? undefined : "tone-info"}>
          {group.parts_available} of {group.parts_out_all || group.parts_total}
        </td>
        <td className="num">{group.bytes > 0 && sizeLabel(group.bytes)}</td>
        <td>{season !== null && group.bytes > 0 && <SliderOf files={seasonFiles(got, season)} most={most} profileId={profileId} own={got.title.profile_id} />}</td>
        <td>
          {season !== null &&
            (wanted
              ? wantable &&
                group.parts_out_all > 0 && (
                  <ButtonSecondary label={`${RELEASE_CHOICE_LABEL.pick} ${name}`} onClick={() => onPick(season)}>
                    {RELEASE_CHOICE_LABEL.pick}…
                  </ButtonSecondary>
                )
              : group.parts_available > 0 && (
                  <ButtonSecondary label={`Delete ${name}`} pending={edit?.delete} onClick={() => onEdits(seasonEdited(edits, season, { delete: edit?.delete ? undefined : true }))}>
                    Delete
                  </ButtonSecondary>
                ))}
        </td>
      </tr>
      {open &&
        (group.parts ? (
          <Episodes parts={group.parts} files={got.media_files} got={got} profileId={profileId} most={most} again={again} />
        ) : (
          season !== null && <SeasonParts season={season} got={got} profileId={profileId} most={most} again={again} />
        ))}
    </>
  );
}

/** A season `title_get` served without its Parts: read once it opens. */
function SeasonParts({ season, ...rest }: Shared & { season: number }) {
  const loaded = useSeasonRead(rest.got.title.id, season);
  if (loaded.status !== "ready") {
    return (
      <tr>
        <td colSpan={7}>{loaded.status === "failed" ? <ErrorBox error={loaded.error} /> : <Loading />}</td>
      </tr>
    );
  }
  return <Episodes {...rest} parts={partsOf(loaded.value, season)} files={loaded.value?.media_files ?? []} />;
}

function Episodes({ parts, files, got, profileId, most, again }: Shared & { parts: DatedPart[]; files: TitleFile[] }) {
  const names = useNames();
  const gone = new Map(got.file_gone.flatMap((warning) => warning.parts.map((part) => [part.id, warning.id] as const)));
  const jobs = new Map(got.jobs.map((job) => [job.id, job] as const));
  const canceling = new Set<string>();
  const upgradeOf = (part: DatedPart) => {
    const job = jobs.get(got.upgrades.find((one) => one.part_id === part.id)?.job_id ?? "");
    // A Shadow choice shows only on Compare: the Part reads as it would without it (#3079).
    return job?.shadowed_at ? undefined : job;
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
      const first = download && !canceling.has(download.client_download_id);
      if (download) canceling.add(download.client_download_id);
      const job = first ? got.jobs.find((one) => one.client_download_id === download.client_download_id) : undefined;
      return (
        <tr key={part.id} className={`episode${part.state === "missing" ? " missing" : its.length > 0 || part.state !== "skipped" ? "" : " off"}`}>
          <td />
          <td>
            <div className="episode-name">
              <span className="tone-info figure">{part.number === null ? "" : `E${String(part.number).padStart(2, "0")}`}</span>
              <span>{part.name !== null && undated(episodeName(part.name))}</span>
            </div>
          </td>
          <td className="tone-info">{date && dayLabel(date)}</td>
          <td>
            <PartWord part={part} download={download} gone={gone.get(part.id)} upgrade={upgrade} />
            {its.map((file) => (
              <Fragment key={file.id}>
                {file.unchecked && <span className="tone-info">{UNCHECKED_WORD[file.unchecked]}</span>}
                {file.not_found && <span className="tone-error">{NOT_FOUND}</span>}
              </Fragment>
            ))}
            {upgrade?.release_name && <ReleaseName name={upgrade.release_name} className="muted" />}
            {warning && <WantFileAgain warning={warning} about={code} />}
          </td>
          <td className="num">{its.length > 0 ? sizeLabel(its.reduce((sum, file) => sum + file.bytes, 0)) : download && <InClient download={download} />}</td>
          <td>{its.length > 0 && <SliderOf files={its} most={most} profileId={profileId} own={got.title.profile_id} />}</td>
          <td>
            {job && download && <CancelDownload jobId={job.id} titleId={got.title.id} download={liveDownload(download)} />}
            {its.map((file) => (
              <Help key={file.id} details text={fileHover(file, names)} about={code} />
            ))}
          </td>
        </tr>
      );
    });
}

/** Gone, opening the Warning, while its file is gone and nobody wants it again; a held Part's running upgrade in its stead; Unsure beside Missing. */
function PartWord({ part, download, gone, upgrade }: { part: DatedPart; download?: DownloadProgress; gone?: string; upgrade?: Job }) {
  useNow();
  if (upgrade) {
    const running = upgrade.download && liveDownload(upgrade.download);
    const { word, tone } = jobWord(upgrade, running);
    return <span className={pillClass(tone)}>{upgrade.stage === "fetch" && running ? downloadsLabel([running]) : word}</span>;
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

/** An episode's share of a Download, whose bar is in the Release line. */
function InClient({ download }: { download: DownloadProgress }) {
  useNow();
  return <span>{inClientWords(liveDownload(download))}</span>;
}

/** An episode file's facts behind its details mark: where it is, what its headers say, when it came in, and the Release it was placed from. */
function fileHover(file: TitleFile, names: Names): string {
  const { runtime, picture } = headerLabels(file);
  const upgrade = file.wants_better ? "Upgrade" : undefined;
  const facts = [file.path, runtime, picture, heldHdrLabel(file), momentLabel(file.added_at, Date.now()), upgrade].filter(Boolean).join(" · ");
  const from = originOf(file);
  const origin = from && [from.release_name, originWords(file, names.tracker)].filter(Boolean).join(" · ");
  return [facts, origin, ...trackLines(file.tracks).map(({ kind, line }) => `${kind} ${line}`)].filter(Boolean).join("\n");
}
