// The settings lines of a Title's page. Each edits the page's draft; Search and Cancel… act at once.
import { type ReactNode } from "react";
import { ButtonSecondary } from "./button";
import { CancelDownload } from "./cancel-download";
import { isTitleKept, titleMark } from "./cleanup-state";
import { PathName, ReleaseName, Spinner, WantLine, WantPill, When, Why, useSettled } from "./common";
import { useHold } from "./form-hold";
import { Help } from "./help";
import type { FreeText } from "./free-text";
import { HitAndRuns } from "./hit-and-runs";
import { ProfileSelect } from "./profile-select";
import { fetching } from "./live-downloads";
import { liveDownload, useNow } from "./live";
import { Progress } from "./progress";
import { isWantable } from "./rematch";
import { offersNewEpisodes } from "./scope";
import { asks } from "./scope-adding";
import { SettingLine } from "./setting-line";
import { useSizeBrief } from "./size-slider";
import { Checkbox } from "./checkbox";
import { useRoots } from "./title-dialogs";
import { draftedWords, needsProfile, newEpisodesOn, searchesSaid, type EditKey, type Refused, type TitleEdits } from "./title-draft";
import { ChangeMatch, MediaPathLine, SearchNow, TagEditor, missedLines, useAttempt, titleAt, useSearchPlan, useTagOrder, type HeadPanel } from "./title-head";
import { movingPlaces } from "./title-places";
import type { Planned } from "./title-save";
import { WhyTags } from "./title-tags-why";
import { useNames } from "./tracker-names";
import { pickOff, searchOff } from "./want-actions";
import { useClientName } from "./settings";
import { useKeep } from "./use-keep";
import type { DatedPart, DownloadProgress, NotSearched, SaveLooks, TitleReadOutput, TitleMoveOutput, Warning } from "./types";
import { ATTEMPT_OUTCOME_LABEL, KEEP_FIRST, KEPT_FOR_GOOD, NO_UPGRADES, METADATA_SOURCE_LABEL, RELEASE_CHOICE_LABEL, WANTED_LABEL, NO_MATCH_LABEL, NO_MATCH_YET, REMOVED_ONCE_REPLACED, REQUIRED, RULED_OUT_LABEL, DOWNLOAD_LINE, CHECKING_LABEL, barredBy, clientSays, countOf, deletionWords, downloadLine, downloadsLine, filesLeftLines, isMoving, isShow, lastSearchWord, missedLead, someSeasonWanted, troubled, wantedWords, withoutYear } from "./words";
import { WantFileAgain } from "./pages/Warnings";

export function TitleLines(props: {
  got: TitleReadOutput;
  edits: TitleEdits;
  /** What they would have it look for (`useLooks`). */
  looks: SaveLooks | null | undefined;
  refused: Refused;
  planned: Planned;
  again: Map<string, Warning>;
  onEdit: (change: TitleEdits) => void;
  onPanel: (panel: HeadPanel) => void;
}) {
  const { got, edits, looks, refused, planned, again, onEdit, onPanel } = props;
  const { title, want } = got;
  const show = isShow(title.kind);
  const line = (key: Exclude<EditKey, `season.${number}`>) => ({ changed: key in edits, error: refused[key] });
  const undo = (key: Exclude<keyof TitleEdits, "seasons">) => edits[key] !== undefined && <ButtonSecondary onClick={() => onEdit({ [key]: undefined })}>Undo</ButtonSecondary>;
  const { ids } = title;
  const sizeBrief = useSizeBrief(got);
  const unprofiled = needsProfile(title, edits);
  useHold(unprofiled || planned.asking || Object.keys(planned.refused).length > 0);
  const attempt = useAttempt(title);
  const tags = useTagOrder(title);
  const matched = (want ? want.matched : ids.tmdb_id != null || ids.tvdb_id != null || ids.imdb_id != null) && !(attempt.status === "ready" && attempt.value.items.length > 0);
  const source = show && ids.tvdb_id != null ? METADATA_SOURCE_LABEL.tvdb : METADATA_SOURCE_LABEL.tmdb;
  const entry = (one: { name: string; year?: number | null }) => `${source}: ${withoutYear(one.name, one.year)}${one.year == null ? "" : `, ${one.year}`}`;
  return (
    <div className="setting-lines">
      <SettingLine label="Profile" {...line("profile")} error={unprofiled ? REQUIRED : refused.profile}>
        <ProfileSelect
          brief={sizeBrief(edits.profile ?? title.profile_id ?? "")}
          value={edits.profile ?? title.profile_id ?? ""}
          onChange={(profile) => onEdit({ profile })}
        />
      </SettingLine>
      {!show && got.media_files.length === 0 && isWantable(title) && (
        <SettingLine label={WANTED_LABEL} {...line("wanted")}>
          <Checkbox type="switch" label={WANTED_LABEL} on={edits.wanted ?? !asks(want)} onChange={(wanted) => onEdit({ wanted })} />
        </SettingLine>
      )}
      <ReleaseLine got={got} edits={edits} looks={looks} again={again} {...line("release")} undo={undo("release")} onPanel={onPanel} />
      <SettingLine
        label="Media path"
        {...line("move")}
        actions={
          <>
            {undo("move")}
            <ButtonSecondary onClick={() => onPanel({ move: true })}>Move to…</ButtonSecondary>
          </>
        }
      >
        <div className="setting-line-stack">
          {edits.move ? <Moved got={got} plan={edits.move} /> : <MediaPathLine title={title} files={got.media_files} />}
          {!edits.move && filesLeftLines("Not moved", got.unmoved ?? []).map((line) => <Why key={line}>{line}</Why>)}
          {!edits.move && filesLeftLines("Old file not deleted", got.undeleted ?? []).map((line) => <Why key={line}>{line}</Why>)}
        </div>
      </SettingLine>
      <SettingLine label="Tags" {...line("tags")} actions={tags.from.length > 0 && <WhyTags tags={tags.from} />}>
        <TagEditor of={title} listed={tags.ordered} edits={edits.tags} onEdit={(next) => onEdit({ tags: next })} />
      </SettingLine>
      {show && offersNewEpisodes(title.status) && (
        <SettingLine
          label={
            <>
              New episodes <Help about="New episodes" tip="title.new_episodes" />
            </>
          }
          {...line("newEpisodes")}
        >
          <Checkbox type="switch" label="New episodes" on={newEpisodesOn(got, edits)} disabled={!isWantable(title) || !!titleMark(got)} onChange={(newEpisodes) => onEdit({ newEpisodes })} />
          {titleMark(got) && <span className="type-small tone-info">{KEEP_FIRST}</span>}
        </SettingLine>
      )}
      <SettingLine
        label="Match"
        {...line("match")}
        actions={
          <>
            {undo("match")}
            <ChangeMatch title={title} want={want} onOpen={() => onPanel({ rematch: true })} />
          </>
        }
      >
        <div className="setting-line-stack">
          {edits.match ? (
            <>
              <s className="tone-info">{entry(title)}</s>
              <span className="tone-pending">{entry(edits.match)}</span>
            </>
          ) : matched ? (
            entry(title)
          ) : (
            <NoMatchYet got={got} />
          )}
        </div>
      </SettingLine>
      <SettingLine
        label={
          <>
            Locked <Help about="Locked" tip="title.locked" />
          </>
        }
        {...line("locked")}
      >
        <Checkbox type="switch" label="Locked" on={edits.locked ?? title.locked} onChange={(locked) => onEdit({ locked })} />
      </SettingLine>
      <CleanupLine got={got} />
      <OnceSaved edits={edits} planned={planned} />
    </div>
  );
}

/** Its mark for cleanup with Keep, or that it was kept; no line where it has neither. */
function CleanupLine({ got }: { got: TitleReadOutput }) {
  const now = useNow();
  const keep = useKeep(got.title, null);
  const mark = titleMark(got);
  if (!mark) {
    return isTitleKept(got) && got.media_files.length + got.seasons.reduce((held, group) => held + group.parts_available, 0) > 0 ? (
      <SettingLine label="Cleanup">
        <span className="tone-info">{KEPT_FOR_GOOD}</span>
      </SettingLine>
    ) : null;
  }
  return (
    <SettingLine label={<>Cleanup <Help tip="cleanup.keep" about="Cleanup" /></>} finding error={keep.refused} actions={<ButtonSecondary {...keep.button}>Keep</ButtonSecondary>}>
      <span className="tone-attention">{deletionWords(mark, now)}</span>
      {/* A kept season under the mark still gets them. */}
      {!someSeasonWanted(got) && <span className="type-small tone-info">{NO_UPGRADES}</span>}
    </SettingLine>
  );
}

/** Why it has no match, and when Bowerbird looks it up again. */
function NoMatchYet({ got: { want, want_state: state, look_up } }: { got: TitleReadOutput }) {
  if (state !== "not_matched") return <span className="tone-info">{NO_MATCH_LABEL}</span>;
  return (
    <span className="tone-info">
      {(look_up && NO_MATCH_YET[look_up]) ?? "None yet"}
      {look_up && want?.match_at && (
        <>
          . Next try <When at={want.match_at} due />
        </>
      )}
    </span>
  );
}

/** What it looks for or downloads, or the Release picked for a film. */
function ReleaseLine(props: { got: TitleReadOutput; edits: TitleEdits; looks: SaveLooks | null | undefined; again: Map<string, Warning>; changed: boolean; error?: FreeText; undo: ReactNode; onPanel: (panel: HeadPanel) => void }) {
  const { got, edits, looks, again, changed, error, undo, onPanel } = props;
  const { title, want, downloads, jobs, media_files: files } = got;
  const show = isShow(title.kind);
  const parts = got.seasons.flatMap((group) => group.parts ?? []);
  const searched = useSearchPlan(title);
  const plan = searched.status === "ready" ? searched.value : undefined;
  const at = titleAt(got, plan);
  const wanted = show ? someSeasonWanted(got) : files.length > 0 || (!!want && want.state !== "canceled");
  const running = show ? undefined : downloads[0];
  const moving = got.want_state === "processing" || (!!running && isMoving(liveDownload(running)));
  const job = show ? undefined : jobs.find((one) => (running ? one.client_download_id === running.client_download_id : fetching(one)));
  const incomplete = show ? undefined : parts.flatMap((part) => again.get(part.id) ?? [])[0];
  return (
    <SettingLine
      label={DOWNLOAD_LINE}
      changed={changed}
      error={error}
      actions={
        <>
          {undo}
          <CancelDownload jobId={job?.id} titleId={title.id} download={running && liveDownload(running)} />
          <SearchNow title={title} state={want?.state} planned={at.planned.length > 0} off={searchOff(at, parts, wanted)} />
          {!show && (
            <ButtonSecondary off={pickOff(at, { out: !!parts[0]?.out, moving, replacing: !!running && files.length > 0 })} onClick={() => onPanel({ pick: {} })}>
              {RELEASE_CHOICE_LABEL.pick}…
            </ButtonSecondary>
          )}
        </>
      }
    >
      <div className="setting-line-stack">
        {edits.release ? (
          <span className="tone-pending">
            <ReleaseName name={edits.release.name} />
          </span>
        ) : running ? (
          <FilmDownload download={running} name={job?.release_name} />
        ) : downloads.length > 0 ? (
          <ShowDownloads downloads={downloads} />
        ) : (
          <>
            {job?.release_name && <ReleaseName name={job.release_name} />}
            <Looking got={got} edits={edits} looks={looks} barred={barredBy(plan?.not_searched)} parts={parts} />
          </>
        )}
        {incomplete && <WantFileAgain warning={incomplete} off={titleMark(got) && { text: KEEP_FIRST }} />}
      </div>
    </SettingLine>
  );
}

/** What a Save does that no edited line says. Last, so it moves no control (rule 34). */
function OnceSaved({ edits, planned: { asking, search, canceled, ruled_out: ruledOut } }: { edits: TitleEdits; planned: Planned }) {
  // Most answers come at once; a new match asks the metadata source first.
  const slow = useSettled(asking ? "asking" : "") !== "" && asking;
  const searches = edits.match && search ? searchesSaid(search.seasons, edits.match) : undefined;
  if (!slow && !searches && canceled.length + ruledOut.length === 0) return null;
  const names = (jobs: Planned["canceled"]) => jobs.map((job) => job.release_name && <ReleaseName key={job.job_id} name={job.release_name} />);
  return (
    <SettingLine label="Once saved">
      <div className="setting-line-stack">
        {slow && <Spinner label={CHECKING_LABEL} />}
        {searches && <span className="tone-pending">{searches}</span>}
        {canceled.length > 0 && (
          <>
            <span className="tone-pending">Stops {countOf(canceled.length, "download")}:</span>
            {names(canceled)}
            <HitAndRuns lines={canceled.flatMap((job) => job.hit_and_run ?? [])} />
          </>
        )}
        {ruledOut.length > 0 && (
          <>
            <span className="tone-pending">{RULED_OUT_LABEL}:</span>
            {names(ruledOut)}
            <span className="type-small tone-info">{REMOVED_ONCE_REPLACED}</span>
          </>
        )}
      </div>
    </SettingLine>
  );
}

/** Its Release, how far it is, and that in words; amber while no data comes. */
function FilmDownload({ download, name }: { download: DownloadProgress; name?: string | null }) {
  const now = useNow();
  const live = liveDownload(download);
  const says = clientSays(live, useClientName());
  return (
    <div className="release-download">
      {name && <ReleaseName name={name} />}
      <Progress value={live.progress} queued={live.state === "queued"} />
      <span className="type-small tone-info">
        {downloadLine(live, now)}
      </span>
      {live.stuck && <Why tone="attention">{says}</Why>}
    </div>
  );
}

/** All of them in one line; each episode's own is in its season. */
function ShowDownloads({ downloads }: { downloads: DownloadProgress[] }) {
  useNow();
  return <span className="tone-info">{downloadsLine(downloads.map(liveDownload))}</span>;
}

/** What it looks for, in words; a state a person can clear, as the Wants page words it; then the last search and what it missed. */
function Looking(props: { got: TitleReadOutput; edits: TitleEdits; looks: SaveLooks | null | undefined; barred?: NotSearched; parts: DatedPart[] }) {
  const { got, edits, looks, barred, parts } = props;
  const { title, want: detail, want_state: state } = got;
  const names = useNames();
  const drafted = draftedWords(got, edits, looks);
  const words = wantedWords(got, parts, Date.now(), barred);
  const missing = state !== "not_matched" && parts.some((part) => part.state === "missing");
  const last = detail?.last_attempt?.at ?? detail?.searched_at;
  const missed = missing && detail ? missedLines(detail, parts) : [];
  const show = isShow(title.kind);
  const attempt = detail?.last_attempt;
  // One miss that found Releases says why itself, on its own line below.
  const one = detail?.missed.length === 1 && detail.missed[0].releases > 0 ? detail.missed[0] : undefined;
  const lead = !one ? lastSearchWord(attempt?.outcome) : missed.length > 0 ? undefined : missedLead(one, names.tracker);
  // A show never searched, or whose last search took a Release or still runs, has nothing to say here.
  const quiet = show && !!detail && (!last || (!!attempt && !lead && missed.length === 0));
  return (
    <>
      {drafted && <span className="tone-pending">{drafted}</span>}
      {/* Under a draft's words it keeps its height, so nothing below moves (rule 34). */}
      <div className={`setting-line-stack${drafted ? " held-room" : ""}`} aria-hidden={!!drafted || undefined}>
        {detail && state && troubled(state) ? (
          <>
            <span>
              <WantPill state={state} kind={title.kind} />
            </span>
            <WantLine want={detail} linked={false} />
          </>
        ) : (
          <span className={missing ? undefined : "tone-info"}>
            {words}
          </span>
        )}
        {missing && !quiet && (
          // Its height is held while it is read.
          <span className="type-small tone-info last-search">
            {last && (
              <>
                Last search <When at={last} />
                {lead && ": "}
              </>
            )}
            <span className={show ? "nowrap" : undefined}>
              {last && lead}
              {missed.length === 0 && lead === ATTEMPT_OUTCOME_LABEL.failed && <Help tip="attempt.failed" about={lead} />}
            </span>
          </span>
        )}
        {missing && !quiet && missed.length > 0 && (
          <div className="type-small tone-info">
            {missed.map((line, at) => (
              <div key={at}>{line}</div>
            ))}
          </div>
        )}
      </div>
    </>
  );
}

/** Where its files are, struck, and where Save moves them; with none, the Media paths alone. */
function Moved({ got, plan }: { got: TitleReadOutput; plan: TitleMoveOutput }) {
  const roots = useRoots();
  const places = plan.folder === null ? [{ path: "" }] : movingPlaces(got.media_files, isShow(got.title.kind), plan);
  const at = (id: string, path: string) => [roots.get(id) ?? id, path].filter(Boolean).join("/");
  return (
    <>
      {places.map(({ path }) => (
        <s key={path} className="tone-info">
          <PathName path={at(plan.from, path)} />
        </s>
      ))}
      {places.map(({ path }) => (
        <span key={path} className="tone-pending">
          <PathName path={at(plan.to, path)} />
        </span>
      ))}
    </>
  );
}
