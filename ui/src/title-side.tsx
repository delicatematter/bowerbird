// The left column of a Title's page: its poster, its state and what its file is. Nothing here is set.
import { Fragment, type ReactNode } from "react";
import { Poster, ReleaseName } from "./common";
import { Help } from "./help";
import { liveDownload, useNow } from "./live";
import { Link } from "./router";
import type { DatedPart, TitleFile, TitleGetOutput } from "./types";
import {
  GONE_LABEL,
  INCOMPLETE_WORD,
  LENGTH_LABEL,
  NOT_FOUND,
  PART_STATE_LABEL,
  RECOGNIZED_BY,
  UNCHECKED_WORD,
  WANT_STATE_LABEL,
  audioFacts,
  dateLabel,
  daysAhead,
  durationLabel,
  isShow,
  momentLabel,
  notFoundLabel,
  sharedWords,
  shortQuality,
  sizeLabel,
  stateNote,
  subtitleFacts,
  titleState,
  upgradesOnly,
  videoFacts,
  wantStateTip,
} from "./words";
import { useNames } from "./tracker-names";
import { heldRunningSeconds } from "./rematch";

type Row = [name: string, value: ReactNode];

export function TitleSide({ got }: { got: TitleGetOutput }) {
  const { title, media_files: files, seasons } = got;
  const part = isShow(title.kind) ? undefined : seasons[0]?.parts?.[0];
  const rows = isShow(title.kind) ? showFacts(got) : files.length > 0 ? filmFacts(got) : noFile(part, got.file_gone.length > 0 && part?.state === "skipped");
  return (
    <aside className="title-side">
      <Poster url={title.poster} />
      <State got={got} part={part} />
      <dl className="title-side-facts">
        {rows.map(([name, value]) => (
          <Fragment key={name}>
            <div>
              <dt className="type-control">{name}</dt>
              <dd>{value}</dd>
            </div>
            {name === "Quality" && !isShow(title.kind) && <Origin file={files[0]} />}
          </Fragment>
        ))}
      </dl>
    </aside>
  );
}

/** The card's word for it. Everything out is held while a show waits for new episodes, so it reads In Library. */
function State({ got, part }: { got: TitleGetOutput; part?: DatedPart }) {
  const now = useNow();
  const gone = part?.state === "skipped" ? got.file_gone.find((warning) => warning.parts.some(({ id }) => id === part.id)) : undefined;
  const downloads = got.downloads.map(liveDownload);
  const { word, tone } =
    got.want_state === "may_return" || (got.want_state === "unreleased" && got.parts_available > 0) || upgradesOnly({ ...got, downloads })
      ? { word: PART_STATE_LABEL.available }
      : titleState({ ...got, downloads }, false);
  const trouble = !!gone || tone === "trouble";
  const stalled = !trouble && downloads.some((download) => download.stuck) && word === WANT_STATE_LABEL.stalled;
  const note = !trouble && stateNote({ ...got, downloads }, got.seasons.flatMap((group) => group.parts ?? []), now);
  return (
    <div className="title-side-state">
      <p className={`type-title${trouble ? " tone-error" : stalled ? " tone-attention" : ""}`}>
        {gone ? <Link to={`/settings/warnings/${gone.id}`}>{GONE_LABEL}</Link> : word}
        {!gone && trouble && got.want_state && <Help tip={wantStateTip(got.want_state, got.title.kind)} about={word} />}
      </p>
      {note && <p className="tone-info">{note}</p>}
    </div>
  );
}

function filmFacts(got: TitleGetOutput): Row[] {
  const files = got.media_files;
  const [file] = files;
  const pieces = files.filter((one) => one.piece != null);
  const bytes = (pieces.length > 0 ? pieces : files.slice(0, 1)).reduce((sum, one) => sum + one.bytes, 0);
  const seconds = heldRunningSeconds(files);
  const wrong = fileTrouble(got, files);
  return filled([
    ["File", got.not_found > 0 ? notFound(wrong) : wrong],
    ["Files", files.length > 1 && files.length],
    ["Size", sizeLabel(bytes)],
    ["Quality", shortQuality(file.quality, file.revision)],
    ["Video", videoFacts({ ...file, bytes, running_seconds: seconds })],
    ["Audio", audioFacts(file.tracks)],
    ["Subtitles", subtitleFacts(file.tracks)],
    ["Runs", seconds && durationLabel(seconds)],
    ["Added", dateLabel(file.added_at)],
  ]);
}

function showFacts(got: TitleGetOutput): Row[] {
  const files = got.media_files;
  return filled([
    ["Episodes", `${got.parts_available} of ${got.parts_out_all}`],
    ["Files", notFound(notFoundLabel(got.title.kind, got.not_found))],
    ["Size", got.bytes > 0 && sizeLabel(got.bytes)],
    ["Quality", sharedWords(files.map((file) => shortQuality({ ...file.quality, hdr: null })))],
    ["Video", sharedWords(files.map((file) => videoFacts({ quality: file.quality, tracks: { video: { codec: file.tracks?.video?.codec } }, bytes: 0 })))],
  ]);
}

const RELEASES: [keyof DatedPart["release_dates"], string][] = [
  ["cinema", "Cinema"],
  ["digital", "Digital"],
  ["physical", "Disc"],
];

function noFile(part: DatedPart | undefined, gone: boolean): Row[] {
  if (gone) return [["File", "Not on disk"]];
  const known = RELEASES.flatMap(([key, name]): [string, string][] => {
    const date = part?.release_dates[key];
    return date ? [[name, date]] : [];
  });
  // Once all are past, no date says when it comes.
  const dates = known.some(([, date]) => daysAhead(date, Date.now())) ? known.map(([name, date]): Row => [name, dateLabel(date)]) : [];
  return filled([["File", "None yet"], ...dates]);
}

const notFound = (words?: string) =>
  words && (
    <>
      {words} <Help tip="title.not_found" about={words} />
    </>
  );

const filled = (rows: Row[]) => rows.filter(([, value]) => value);

/** What a scan or a check found wrong with the files, in the words their cards use. */
function fileTrouble(got: TitleGetOutput, files: TitleFile[]): string {
  const named = (warnings: TitleGetOutput["file_gone"] | undefined) => files.some((file) => (warnings ?? []).some((warning) => warning.paths.includes(file.path)));
  const unchecked = files.find((file) => file.unchecked)?.unchecked;
  return [files.some((file) => file.not_found) && NOT_FOUND, unchecked ? UNCHECKED_WORD[unchecked] : named(got.file_incomplete) && INCOMPLETE_WORD, named(got.file_longer) && LENGTH_LABEL.longer]
    .filter(Boolean)
    .join(", ");
}

/** The Release a file was placed from, else the one it was recognized as. */
export const originOf = (file: TitleFile) => (file.release_name ? { ...file, by: undefined } : file.recognized);

/** Where a film's file came from: its Release, linked to its Tracker's page, the rest behind the mark. */
function Origin({ file }: { file: TitleFile }) {
  const names = useNames();
  const origin = originOf(file);
  if (!origin?.release_name) return null;
  const name = <ReleaseName name={origin.release_name} className="inline" />;
  const more = originWords(file, names.tracker);
  return (
    <div>
      <dt className="type-control">Release</dt>
      <dd>
        {origin.info_url ? (
          <a href={origin.info_url} target="_blank" rel="noreferrer">
            {name}
          </a>
        ) : (
          name
        )}
        {more && <Help details text={more} about={origin.release_name} />}
      </dd>
    </div>
  );
}

/** A file's Tracker and its id there, what told the Release, when it was grabbed, its info hash and the torrent's own name. */
export function originWords(file: TitleFile, tracker: (id: string) => string): string {
  const from = originOf(file);
  if (!from) return "";
  return [
    from.by && RECOGNIZED_BY[from.by],
    from.indexer_id && [tracker(from.indexer_id), from.site_id].filter(Boolean).join(" "),
    file.grabbed_at && `Grabbed ${momentLabel(file.grabbed_at, Date.now())}`,
    from.info_hash && `Info hash ${from.info_hash}`,
    file.torrent_name && `Torrent ${file.torrent_name}`,
  ]
    .filter(Boolean)
    .join(" · ");
}
