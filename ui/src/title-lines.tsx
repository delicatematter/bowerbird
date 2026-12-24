// The settings lines of a Title's page. Each edits the page's draft; Search now and Cancel… act at once.
import { useRef, type ReactNode } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { useCancelDownload } from "./cancel-download";
import { ErrorBox, PathName, ReleaseName, WantLine, WantPill, When, useAction } from "./common";
import { useHold } from "./form-hold";
import { Help } from "./help";
import { ProfileSelect } from "./profile-select";
import { liveDownload, useNow } from "./live";
import { isWantable } from "./rematch";
import { offersNewEpisodes } from "./scope";
import { asks } from "./scope-adding";
import { SettingLine } from "./setting-line";
import { useFits } from "./size-slider";
import { Checkbox } from "./checkbox";
import { useRoots } from "./title-dialogs";
import { draftedWords, needsProfile, newEpisodesOn, tagAdded, tagRemoved, type EditKey, type TitleEdits } from "./title-draft";
import { ChangeMatch, MediaPathLine, SearchNow, TagAdder, canPick, missedLines, useAttempt, useSearchPlan, useTagOrder, useWantDetail, type HeadPanel } from "./title-head";
import { placesOf } from "./title-places";
import { useNames } from "./tracker-names";
import type { DatedPart, DownloadProgress, NotSearched, SaveLooks, TitleGetOutput, TitleMoveOutput, Warning } from "./types";
import { ATTEMPT_OUTCOME_LABEL, METADATA_SOURCE_LABEL, RELEASE_CHOICE_LABEL, WANTED_LABEL, NO_MATCH_LABEL, REQUIRED, barredBy, clientSays, downloadLine, downloadWord, downloadsLine, isMoving, isShow, missedLead, releaseWords, troubled, withoutYear } from "./words";
import { WantFileAgain } from "./pages/Warnings";

/** True from the first time `now` is, until the page is left: a save that ends the need for the room moves nothing (rule 34). */
function useHeldRoom(now: boolean): boolean {
  const held = useRef(now);
  held.current ||= now;
  return held.current;
}

export function TitleLines(props: {
  got: TitleGetOutput;
  edits: TitleEdits;
  /** What they would have it look for (`useLooks`). */
  looks: SaveLooks | null | undefined;
  /** The drafted one too. */
  profileId: string | null;
  refused: Partial<Record<EditKey, string>>;
  again: Map<string, Warning>;
  onEdit: (change: TitleEdits) => void;
  onPanel: (panel: HeadPanel) => void;
}) {
  const { got, edits, looks, profileId, refused, again, onEdit, onPanel } = props;
  const { title, want } = got;
  const show = isShow(title.kind);
  const line = (key: Exclude<EditKey, `season.${number}`>) => ({ changed: key in edits, error: refused[key] });
  const undo = (key: Exclude<keyof TitleEdits, "seasons">) => edits[key] !== undefined && <ButtonSecondary onClick={() => onEdit({ [key]: undefined })}>Undo</ButtonSecondary>;
  const { ids } = title;
  const unprofiled = needsProfile(title, edits);
  useHold(unprofiled);
  const profileRoom = useHeldRoom(show && (title.profile_id === null || profileId === null));
  const attempt = useAttempt(title);
  const matched = (want ? want.matched : ids.tmdb_id != null || ids.tvdb_id != null || ids.imdb_id != null) && !(attempt.status === "ready" && attempt.value.items.length > 0);
  const source = show && ids.tvdb_id != null ? METADATA_SOURCE_LABEL.tvdb : METADATA_SOURCE_LABEL.tmdb;
  const entry = (one: { name: string; year?: number | null }) => `${source}: ${withoutYear(one.name, one.year)}${one.year == null ? "" : `, ${one.year}`}`;
  return (
    <div className="setting-lines">
      <SettingLine label="Profile" {...line("profile")} error={unprofiled ? REQUIRED : refused.profile} room={profileRoom}>
        <ProfileSelect
          brief
          value={edits.profile ?? title.profile_id ?? ""}
          onChange={(profile) => onEdit({ profile })}
        />
      </SettingLine>
      {!show && got.media_files.length === 0 && isWantable(title) && (
        <SettingLine label={WANTED_LABEL} {...line("wanted")}>
          <Checkbox type="switch" label={WANTED_LABEL} on={edits.wanted ?? !asks(want)} onChange={(wanted) => onEdit({ wanted })} />
        </SettingLine>
      )}
      <ReleaseLine got={got} edits={edits} looks={looks} profileId={profileId} again={again} {...line("release")} undo={undo("release")} onPanel={onPanel} />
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
          {got.suggested_media_path_id && !edits.move && <Suggested titleId={title.id} to={got.suggested_media_path_id} onMove={(move) => onEdit({ move })} />}
        </div>
      </SettingLine>
      <SettingLine label="Tags" {...line("tags")}>
        <TagLine got={got} edits={edits} onEdit={onEdit} />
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
          <Checkbox type="switch" label="New episodes" on={newEpisodesOn(got, edits)} disabled={!isWantable(title)} onChange={(newEpisodes) => onEdit({ newEpisodes })} />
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
            <span className="tone-info">{NO_MATCH_LABEL}</span>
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
    </div>
  );
}

/** The Media path its Tags now match: a click drafts the move, Save makes it. */
function Suggested({ titleId, to, onMove }: { titleId: string; to: string; onMove: (plan: TitleMoveOutput) => void }) {
  const action = useAction();
  const plan = () => call<TitleMoveOutput>("title_move", { title_id: titleId, media_path_id: to, plan: true });
  return (
    <span className="suggested">
      Placement rules now pick {to}
      <ButtonSecondary disabled={action.pending} onClick={() => void action.run(plan, onMove)}>
        Move to {to}
      </ButtonSecondary>
      {action.error && <ErrorBox error={action.error} />}
    </span>
  );
}

/** What it looks for or downloads, or the Release picked for a film. */
function ReleaseLine(props: { got: TitleGetOutput; edits: TitleEdits; looks: SaveLooks | null | undefined; profileId: string | null; again: Map<string, Warning>; changed: boolean; error?: string; undo: ReactNode; onPanel: (panel: HeadPanel) => void }) {
  const { got, edits, looks, profileId, again, changed, error, undo, onPanel } = props;
  const { title, want, downloads, jobs, media_files: files } = got;
  const show = isShow(title.kind);
  const parts = got.seasons.flatMap((group) => group.parts ?? []);
  const searched = useSearchPlan(title);
  const plan = searched.status === "ready" ? searched.value : undefined;
  const refused = plan?.not_searched != null;
  const running = show ? undefined : downloads[0];
  const moving = got.want_state === "processing" || (running && isMoving(liveDownload(running)));
  const job = running && jobs.find((one) => one.client_download_id === running.client_download_id);
  const cancel = useCancelDownload({ jobId: job?.id, titleId: title.id, download: running && liveDownload(running) });
  // Looking for nothing, it says one line; what a save starts to look for says up to three.
  const room = useHeldRoom(show && !want);
  const incomplete = show ? undefined : parts.flatMap((part) => again.get(part.id) ?? [])[0];
  return (
    <SettingLine
      label="Release"
      changed={changed}
      error={error}
      actions={
        <>
          {undo}
          {running ? cancel.opener : <SearchNow title={title} want={want} parts={parts} planned={plan?.part_ids ?? []} refused={refused} />}
          {/* A better file on its way is replaced by canceling it first; one moving into the Library, not at all. */}
          {!(running && files.length > 0) && !moving && !show && canPick(title, want, parts) && !refused && <ButtonSecondary onClick={() => onPanel({ pick: {} })}>{RELEASE_CHOICE_LABEL.pick}…</ButtonSecondary>}
        </>
      }
    >
      <div className={`setting-line-stack${room ? " release-room" : ""}`}>
        {edits.release ? (
          <span className="tone-pending">
            <ReleaseName name={edits.release.name} />
          </span>
        ) : running ? (
          <FilmDownload download={running} name={job?.release_name} />
        ) : downloads.length > 0 ? (
          <ShowDownloads downloads={downloads} />
        ) : (
          <Looking got={got} edits={edits} looks={looks} barred={barredBy(plan?.not_searched)} profileId={profileId} parts={parts} />
        )}
        {cancel.asking}
        {cancel.error}
        {incomplete && <WantFileAgain warning={incomplete} />}
      </div>
    </SettingLine>
  );
}

/** Its Release, how far it is, and that in words; amber while no data comes. */
function FilmDownload({ download, name }: { download: DownloadProgress; name?: string | null }) {
  const now = useNow();
  const live = liveDownload(download);
  const says = clientSays(live);
  return (
    <div className="release-download">
      {name && <ReleaseName name={name} />}
      <div
        className="bar"
        data-mark="track"
        role="progressbar"
        aria-label="Download"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(live.progress * 100)}
      >
        <div
          className={live.state === "queued" ? "bar-fill queued" : "bar-fill fetching"}
          data-mark={live.state === "queued" ? "queued" : "fetching"}
          style={{ width: `${live.progress * 100}%` }}
        />
      </div>
      <span className="type-small tone-info">
        {downloadLine(live, now)}
        {live.stuck && says && <Help text={says} about={downloadWord(live)} />}
      </span>
    </div>
  );
}

/** All of them in one line; each episode's own is in its season. */
function ShowDownloads({ downloads }: { downloads: DownloadProgress[] }) {
  useNow();
  return <span className="tone-info">{downloadsLine(downloads.map(liveDownload))}</span>;
}

/** What it looks for, in words; a state a person can clear, as the Wants page words it; then the last search and what it missed. */
function Looking(props: { got: TitleGetOutput; edits: TitleEdits; looks: SaveLooks | null | undefined; barred?: NotSearched; profileId: string | null; parts: DatedPart[] }) {
  const { got, edits, looks, barred, profileId, parts } = props;
  const { title, want, want_state: state } = got;
  const detail = useWantDetail(want, state);
  const names = useNames();
  const fits = useFits(got, profileId);
  const drafted = draftedWords(got, edits, looks, fits);
  const words = releaseWords(got, parts, fits, Date.now(), detail && (detail.last_attempt?.outcome ?? null), barred);
  const missing = parts.some((part) => part.state === "missing");
  const last = detail?.last_attempt?.at ?? detail?.searched_at;
  const missed = missing && detail ? missedLines(detail, parts) : [];
  // Only a film's one miss fits the line; a show's are behind the mark.
  const lead = !isShow(title.kind) && detail?.missed.length === 1 && detail.missed[0].releases > 0 && missedLead(detail.missed[0], names.tracker);
  return (
    <>
      {drafted && <span className="tone-pending">{drafted}</span>}
      {/* Under a draft's words it keeps its height, so nothing below moves (rule 34). */}
      <div className={`setting-line-stack${drafted ? " held-room" : ""}`} aria-hidden={!!drafted || undefined}>
        {want && state && troubled(state) ? (
          <>
            <span>
              <WantPill state={state} kind={title.kind} />
            </span>
            {detail && <WantLine want={detail} linked={false} />}
          </>
        ) : (
          <span className={missing ? undefined : "tone-info"}>
            {/* Its height is held while the last search is read. */}
            {words || "\u00a0"}
            {words === ATTEMPT_OUTCOME_LABEL.failed && <Help tip="attempt.failed" about={words} />}
          </span>
        )}
        {missing && (
          // Its height is held while it is read.
          <span className="type-small tone-info last-search">
            {last && (
              <>
                Last search <When at={last} />
                {lead && `: ${lead}`}
              </>
            )}
            {missed.length > 0 && <Help details about="Last search" text={missed.map((line, at) => <div key={at}>{line}</div>)} />}
          </span>
        )}
      </div>
    </>
  );
}

/** Where its files are, struck, and where Save moves them; with none, the Media paths alone. */
function Moved({ got, plan }: { got: TitleGetOutput; plan: TitleMoveOutput }) {
  const roots = useRoots();
  const places = plan.folder === null ? [{ path: "" }] : placesOf(got.media_files, isShow(got.title.kind)).filter((one) => one.media_path_id === plan.from);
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

/** Its Tags but `film` and `show`, which the head says: one removed struck, one added after them. */
function TagLine({ got, edits, onEdit }: { got: TitleGetOutput; edits: TitleEdits; onEdit: (change: TitleEdits) => void }) {
  const { title } = got;
  const { ordered, fixed } = useTagOrder(title);
  const listed = ordered.filter((tag) => !fixed.includes(tag));
  const { added, removed } = edits.tags ?? { added: [], removed: [] };
  const add = (tag: string) => onEdit({ tags: tagAdded(title, edits.tags, tag) });
  return (
    <ul className="tags">
        {[...listed, ...added].map((tag) => {
          const off = removed.includes(tag);
          const edited = off || added.includes(tag);
          return (
            <li key={tag} className={`tag${edited ? " edited" : ""}`}>
              {off ? <s>{tag}</s> : tag}
              {isShow(title.kind) && <Help tip={`tag.${tag}`} about={tag} />}
              <button type="button" className="link" aria-label={`${off ? "Keep" : "Remove"} Tag ${tag}`} onClick={() => (off ? add(tag) : onEdit({ tags: tagRemoved(title, edits.tags, tag) }))}>
                {off ? "+" : "×"}
              </button>
            </li>
          );
        })}
      <li>
        <TagAdder has={[...title.tags, ...added]} onAdd={add} />
      </li>
    </ul>
  );
}
