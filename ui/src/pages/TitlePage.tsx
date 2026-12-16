import { useEffect, useId, useState, type FormEvent, type ReactNode } from "react";
import { call } from "../api";
import {
  Empty,
  Bar,
  Frames,
  ErrorBox,
  KindTag,
  Loading,
  NotFound,
  PartPill,
  Poster,
  StatePill,
  Tags,
  WantLine,
  WantPill,
  mediaPathPage,
  useAction,
  useLoad,
  useMediaPaths,
  type Loaded,
  ReleaseName,
} from "../common";
import { RunningDownload } from "../cancel-download";
import { offers } from "../want-actions";
import { CancelWant, CancelWantConfirm } from "../cancel-want";
import { Confirm, useConfirm } from "../confirm";
import { TAG_MAX_CHARS, tagOf, tagSuggestions, tagTooLong } from "../placement-rules";
import { type LiveMessage, liveDownload, named, rereadsTitle, useNow } from "../live";
import { Link, navigate } from "../router";
import { say, titleNamed } from "../notice";
import { AddDialog, SearchLink, addWant, type Pick } from "../search";
import { episodesOf, offersNewEpisodes } from "../scope";
import { asked, asks, scopeIsEmpty, seasonInScope, seasonToggled, showClick } from "../scope-adding";
import type {
  MatchAttempt,
  TitleRefreshOutput,
  DatedPart,
  DownloadProgress,
  LibraryUnmatchedOutput,
  MatchAttemptListOutput,
  Part,
  PartState,
  PlacementExplainOutput,
  Scope,
  TagListOutput,
  Title,
  TitleFile,
  TitleGetOutput,
  TitleMetadata,
  TitleSeason,
  TitleSummary,
  TitleRemoveOutput,
  TitleSetOutput,
  Job,
  Kind,
  Want,
  WantGetOutput,
  WantState,
  WantRescopeOutput,
  WantSearchOutput,
  Warning,
} from "../types";
import {
  UNCHECKED_WORD,
  UNMATCHABLE_SHORT,
  WANT_STATE_LABEL,
  containerLabel,
  dateLabel,
  headerLabels,
  minutesLabel,
  revisionWord,
  spanMinutes,
  upgradeWord,
  downloadsLabel,
  episodeCode,
  episodeName,
  episodesLabel,
  fileLabel,
  uncheckedLabel,
  jobWord,
  pillClass,
  isShow,
  partNumbers,
  countOf,
  countsWords,
  inClientWords,
  restOf,
  seasonWords,
  GONE_LABEL,
  REMOVED_LABEL,
  UNSURE_LABEL,
  NUMBERING_TAGS,
  SHOW_STATUS_LABEL,
  qualityLabel,
  seasonLabel,
  seasonsLabel,
  sizeLabel,
  newestFirst,
  titleState,
  notWhole,
  type Tone,
  NOT_FOUND,
  notFoundLabel,
  nameAndYear,
  withoutYear,
  RELEASE_CHOICE_LABEL,
  linesOutDate,
} from "../words";
import type { PickAt } from "../release-pick";
import { TitlePick } from "../title-pick";
import { NeverUpgrade, ProfileSetting } from "../profile-select";
import { type Frame, framesOf, LABELED_FRAMES } from "../frames";
import { AttemptPick, TitleSearch, picksChanged } from "../unmatched";
import { isWantable, offersRematch, rematchInput } from "../rematch";
import { History } from "./TitleHistory";
import { Help } from "../help";
import { Switch } from "../switch";
import { ColumnTable, type Columns } from "../columns";

/** Whether a change from the Live stream touches this Title: an Event naming it, or a Nudge `rereadsTitle` takes. */
export function touchesTitle(change: LiveMessage, got: TitleGetOutput): boolean {
  if (change.kind === "event") return named(change.event).titles.includes(got.title.id);
  return change.kind === "nudge" && rereadsTitle(change.nudge, got);
}

/** The header tab a Title's page lights. */
type TitleTab = "library" | "wants";

export type LitTab = { titleId: string; tab: TitleTab };

/** A wanted Title that is not Held is not in the Library (#340), so it belongs to Wants. */
function tabOf(loaded: Loaded<TitleGetOutput>): TitleTab | undefined {
  if (loaded.status === "loading") return undefined;
  if (loaded.status === "ready" && loaded.value.want && loaded.value.media_files.length === 0) return "wants";
  return "library";
}

/** A film or show: its files, Tags, Profile and where it lives. */
export function TitlePage(props: { titleId: string; onTab: (lit: LitTab) => void }) {
  const { titleId, onTab } = props;
  const loaded = useLoad(
    `title_get:${titleId}`,
    () => call<TitleGetOutput>("title_get", { title_id: titleId, held_or_wanted: true }),
    touchesTitle,
  );
  const tab = tabOf(loaded);
  useEffect(() => {
    if (tab) onTab({ titleId, tab });
  }, [titleId, tab, onTab]);
  const [asking, setAsking] = useState<{ scope?: Scope }>();
  const [rematching, setRematching] = useState(false);
  const [picking, setPicking] = useState<PickAt>();
  const adding = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  const { title, seasons, media_files: files, want, downloads, jobs, upgrades: upgraded, file_gone: fileGone } = loaded.value;
  const show = isShow(title.kind);
  const gone = goneParts(fileGone);
  const parts = seasons.flatMap((group) => group.parts ?? []);
  const held = parts.flatMap(({ season, number, state }) =>
    season != null && number != null && state === "available" ? [{ season, number }] : [],
  );
  const pick: Pick = { kind: title.kind, name: title.name, year: title.year ?? undefined, ids: title.ids, poster: title.poster };
  const wantable = isWantable(title);
  const wantedSeason = (group: TitleSeason) => !!want && group.season != null && seasonInScope(want.scope, group.season);
  const askable = wantable && asks(want);
  const onPick = wantable ? setPicking : undefined;
  // Its Downloads, which the confirm names, when switching the season off cancels the Want.
  const cancels = (group: TitleSeason) =>
    !asks(want) && group.season != null && showClick(want.scope, seasons, { season: group.season }).operation === "want_cancel"
      ? downloads
      : undefined;
  // Asking opens the dialog for a Profile; an open Want's own stands.
  const onWant = wantable
    ? (target: { season: number; number?: number }) => {
        if (asks(want)) {
          // Only what was clicked, as the picker switches a season (#1898, #1921).
          const { season, number } = target;
          const scope = number === undefined ? seasonToggled(asked(target), season, true, episodesOf(parts, held)) : asked(target);
          setAsking({ scope });
          return undefined;
        }
        const click = showClick(want.scope, seasons, target);
        switch (click.operation) {
          case "want_add":
            return addWant(pick, undefined, click.scope);
          case "want_rescope":
            return call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope: click.scope });
          case "want_cancel":
            return call<Want>("want_cancel", { want_id: want.id });
        }
      }
    : undefined;
  // A season all held would ask for nothing: as in the picker, it has no switch (#1921).
  const onWantOf = (group: TitleSeason) =>
    asks(want) && !!group.parts?.length && group.parts.every((part) => part.state === "available") ? undefined : onWant;
  const ordered = newestFirst(seasons);
  // Served without Parts, a season holds and wants nothing: past one, they fold into a row.
  const quiet = ordered.filter((group) => !group.parts);
  const folded = quiet.length > 1 ? quiet : [];
  // One season opens: the newest that holds or wants an episode. Specials stay closed.
  const opened = ordered.find((group) => group.season !== 0 && group.parts?.some((part) => part.state !== "skipped"));
  const filesByPart = byPart(files);
  const downloadByPart = new Map<string, DownloadProgress>();
  for (const download of downloads) {
    for (const id of download.part_ids) downloadByPart.set(id, download);
  }
  const partById = new Map(parts.map((part) => [part.id, part] as const));
  // Served oldest first for the Want page; listed here as the seasons below.
  const shownDownloads = newestFirst(
    downloads.map((download) => {
      const seasons = download.part_ids.flatMap((id) => partById.get(id)?.season ?? []);
      return { download, season: seasons.length > 0 ? Math.min(...seasons) : null };
    }),
  ).map(({ download }) => download);
  const jobById = new Map(jobs.map((job) => [job.id, job] as const));
  const upgrades = new Map<string, Job>();
  for (const { part_id, job_id } of upgraded) {
    const job = jobById.get(job_id);
    if (job) upgrades.set(part_id, job);
  }

  const filmMinutes = spanMinutes(parts[0]?.running);

  const addDialog = asking && (
    <AddDialog
      pick={pick}
      scope={asking.scope}
      profileId={title.profile_id ?? undefined}
      holdsFiles={files.length > 0}
      held={held}
      adding={adding.pending}
      error={adding.error}
      onAdd={(chosen, profileId, scope, mediaPathId, tags, releaseName) =>
        adding
          .run(
            () => addWant(chosen, profileId, scope, mediaPathId, tags, releaseName),
            () => setAsking(undefined),
          )
          .then((worked) => worked && titleNamed(title))
      }
      onClose={() => {
        adding.clear();
        setAsking(undefined);
      }}
    />
  );

  // Asked for again, it comes back with the files it left (BEHAVIORS.md 1.7).
  if (title.removed) {
    return (
      <Empty title={`${title.name} · ${REMOVED_LABEL}`}>
        {wantable ? (
          <button type="button" onClick={() => setAsking({})}>
            Add
          </button>
        ) : (
          <SearchLink>Search</SearchLink>
        )}
        {addDialog}
      </Empty>
    );
  }

  return (
    <article>
      <header className="title-head">
        <div className="gate">
          <Poster url={title.poster} />
        </div>
        <div>
          <h1>{withoutYear(title.name, title.year)}</h1>
          <p className="meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
            {show && title.status && <span>{SHOW_STATUS_LABEL[title.status]}</span>}
            {!show && filmMinutes != null && (
              <span className="figure">{minutesLabel(filmMinutes)}</span>
            )}
            {title.ids.tmdb_id != null && (
              <a
                href={`https://www.themoviedb.org/${show ? "tv" : "movie"}/${title.ids.tmdb_id}`}
                target="_blank"
                rel="noreferrer"
              >
                TMDB
              </a>
            )}
            {title.ids.imdb_id && (
              <a href={`https://www.imdb.com/title/${title.ids.imdb_id}/`} target="_blank" rel="noreferrer">
                IMDb
              </a>
            )}
            <Link to={`/activity?title=${title.id}`}>Activity</Link>
          </p>
          {!want && <Unmatched title={title} />}
          <SearchBetter title={title} parts={parts} />
          {!show && onPick && parts[0]?.out && (
            <div className="actions">
              <button type="button" onClick={() => onPick({})}>
                {RELEASE_CHOICE_LABEL.pick}
              </button>
            </div>
          )}
          {offersRematch(title, want) && !rematching && (
            <ChangeMatch title={title} onOpen={() => setRematching(true)} />
          )}
          {want && offers(want.state, "cancel") && (
            <div className="actions">
              <CancelWant want={want} downloads={downloads} />
            </div>
          )}
          <Remove title={title} wanted={!asks(want)} />
          <TagEditor title={title} />
        </div>
        <Facts
          summary={loaded.value}
          want={want}
          parts={parts}
          files={files}
          gone={gone}
          upgrades={upgrades}
          onWant={askable ? () => setAsking({}) : undefined}
          onAsk={askable ? (scope) => setAsking({ scope }) : undefined}
        />
      </header>

      {!want && <Identify title={title} />}
      {rematching && <Rematch title={title} onDone={() => setRematching(false)} />}
      {picking && <TitlePick key={JSON.stringify(picking)} title={title} at={picking} onClose={() => setPicking(undefined)} />}

      {addDialog}

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes known" />
        ) : (
          <>
            {downloads.length > 0 && (
              <section className="panel">
                <h2>Downloads</h2>
                <ul className="shared">
                  {shownDownloads.map((download) => (
                    <li key={download.client_download_id}>
                      <b>{episodesLabel(partNumbers(download.part_ids.flatMap((id) => partById.get(id) ?? [])))}</b>
                      <RunningDownload titleId={title.id} jobs={jobs} download={download} />
                    </li>
                  ))}
                </ul>
              </section>
            )}
            {ordered
              .filter((group) => !folded.includes(group))
              .map((group) => (
                <Season
                  key={group.season ?? "none"}
                  title={title}
                  group={group}
                  filesByPart={filesByPart}
                  downloadByPart={downloadByPart}
                  gone={gone}
                  upgrades={upgrades}
                  open={group === opened}
                  wanted={wantedSeason(group)}
                  cancels={cancels(group)}
                  onWant={onWantOf(group)}
                  onPick={onPick}
                />
              ))}
            {folded.length > 0 && (
              <Folded seasons={folded}>
                {folded.map((group) => (
                  <Season
                    key={group.season ?? "none"}
                    title={title}
                    group={group}
                    filesByPart={filesByPart}
                    downloadByPart={downloadByPart}
                    gone={gone}
                    upgrades={upgrades}
                    open={false}
                    wanted={wantedSeason(group)}
                    cancels={cancels(group)}
                    onWant={onWantOf(group)}
                    onPick={onPick}
                  />
                ))}
              </Folded>
            )}
          </>
        )
      ) : (
        <Film titleId={title.id} parts={parts} files={files} downloads={downloads} jobs={jobs} />
      )}

      <Unchecked files={files} />
      <History title={title} />
    </article>
  );
}

/** Why the worker left a Title taken in from disk without details, if it did. */
function useAttempt(title: Title) {
  return useLoad(
    `match_attempt_list:title:${title.id}`,
    () => call<MatchAttemptListOutput>("match_attempt_list", { title_id: title.id, limit: 1 }),
    picksChanged,
  );
}

function Unmatched({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (title.needs_pick) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" label={WANT_STATE_LABEL.needs_pick} />
      </p>
    );
  }
  if (attempt?.not_found) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" label="Not found" />
        <span className="muted">
          Searched: {nameAndYear(attempt.name, attempt.year)}
        </span>
      </p>
    );
  }
  if (attempt) return <LookupFailed attempt={attempt} />;
  return null;
}

/** The Metadata source could not be reached: why behind the question mark, a failed Retry's why once it has one. */
function LookupFailed({ attempt }: { attempt: MatchAttempt }) {
  const action = useAction();
  return (
    <p className="want-line">
      <span className="pill pill-trouble">Lookup failed</span>
      <Help text={action.error?.message ?? attempt.reason} about="Lookup failed" />
      <button
        type="button"
        disabled={action.pending}
        onClick={() => action.run(() => call<TitleRefreshOutput>("title_refresh", { title_id: attempt.title_id }))}
      >
        Retry
      </button>
    </p>
  );
}

/** Hidden while the Match panel is the picker: the worker has not matched it. */
function ChangeMatch({ title, onOpen }: { title: Title; onOpen: () => void }) {
  const loaded = useAttempt(title);
  if (loaded.status !== "ready" || loaded.value.items.length > 0) return null;
  return (
    <div className="actions">
      <button type="button" onClick={onOpen}>
        Change match…
      </button>
    </div>
  );
}

/** Pick another entry for a matched Title; its files and Want stay. */
function Rematch({ title, onDone }: { title: Title; onDone: () => void }) {
  const pick = useAction();
  const choose = (picked: TitleMetadata) =>
    pick.run(() => call<TitleRefreshOutput>("title_refresh", rematchInput(title, picked)), onDone);
  return (
    <section className="panel">
      <h2>Change match</h2>
      <TitleSearch
        kinds={[title.kind]}
        first={{ kind: title.kind, name: title.name, year: "" }}
        onPick={choose}
        onBack={onDone}
        busy={pick.pending}
      />
      {pick.error && <ErrorBox error={pick.error} />}
    </section>
  );
}

/** Search and pick the match of a Title taken in from disk that has none. */
function Identify({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (!attempt) return null;
  return (
    <section className="panel">
      <AttemptPick attempt={attempt} head={<h2>Match</h2>} />
    </section>
  );
}

/** The Classifier's Tags first, then those people added apart; `film` or `show` cannot be removed. */
export function TagEditor({ title }: { title: Title }) {
  const [typed, setTyped] = useState("");
  const action = useAction();
  const [removing, setRemoving] = useState<string[]>([]);
  useEffect(() => {
    setRemoving((before) => before.filter((tag) => title.tags.includes(tag)));
  }, [title.tags.join(",")]);
  useEffect(() => {
    if (action.error) setRemoving([]);
  }, [action.error]);
  const adder = useAction();
  // What tag_add will keep, shown before it is sent.
  const form = tagOf(typed);
  const tooLong = tagTooLong(form);
  const mediaPaths = useMediaPaths();
  const knownTags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  const offered = form ? tagSuggestions(form, knownTags).filter((tag) => !title.tags.includes(tag)) : [];
  const suggestions = useId();
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!form || tooLong || adder.pending) return;
    adder.run(() => call<Title>("tag_add", { title_id: title.id, tag: form }), () => setTyped(""));
  };
  const origins = useLoad(
    `tag_list:${title.id}:${title.tags.join(",")}`,
    () => call<TagListOutput>("tag_list", { title_id: title.id }),
    false,
  );
  const derived = new Set(
    origins.status === "ready"
      ? origins.value.tags.filter((tag) => tag.origin === "classifier").map((tag) => tag.tag)
      : [],
  );
  // The kind badge says it already; removed, it would stay gone through every refresh
  // and the Media path holding it would lose the Title.
  const known = origins.status === "ready";
  const fixed = [title.kind].filter((tag) => !known || derived.has(tag));
  const help = isShow(title.kind) ? NUMBERING_TAGS : undefined;
  const remove = (tag: string) => {
    setRemoving((before) => [...before, tag]);
    action.run(() => call<Title>("tag_remove", { title_id: title.id, tag }));
  };
  // Until the origins load, every Tag shows as the Classifier's.
  const added = known ? title.tags.filter((tag) => !derived.has(tag)) : [];
  const classified = known ? title.tags.filter((tag) => derived.has(tag)) : title.tags;
  return (
    <div className="tag-editor">
      {(classified.length > 0 || added.length === 0) && (
        <Tags tags={classified} onRemove={remove} fixed={fixed} pending={removing} help={help} />
      )}
      {added.length > 0 && (
        <div className="tags-added">
          <span className="muted">Added:</span>
          <Tags tags={added} onRemove={remove} pending={removing} help={help} />
        </div>
      )}
      <form className="toolbar" onSubmit={add}>
        <input
          aria-label="Add tag"
          placeholder="Add tag"
          list={suggestions}
          value={typed}
          aria-invalid={tooLong || undefined}
          onChange={(event) => {
            setTyped(event.target.value);
            adder.clear();
          }}
        />
        <datalist id={suggestions}>
          {offered.map((tag) => (
            <option key={tag} value={tag} />
          ))}
        </datalist>
        {form && form !== typed.trim() && (
          <span className={tooLong ? "tag tag-form too-long" : "tag tag-form"} aria-label={`Saved as ${form}`}>
            {form}
          </span>
        )}
        <button type="submit" disabled={!form || tooLong || adder.pending}>
          Add
        </button>
        {tooLong && <span className="field-error">At most {TAG_MAX_CHARS} characters</span>}
      </form>
      {adder.error && <ErrorBox error={adder.error} />}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** Every fact beside the poster, as on the Want page. */
function Facts(props: {
  summary: TitleSummary;
  want: TitleGetOutput["want"];
  parts: DatedPart[];
  files: TitleFile[];
  gone: Map<string, string>;
  upgrades: Map<string, Job>;
  onWant?: () => void;
  onAsk?: (scope: Scope) => void;
}) {
  const { summary, parts, files, gone, upgrades, onWant, onAsk } = props;
  const { title, downloads } = summary;
  // BEHAVIORS 1.29.
  const headWant = summary.want_state == null ? undefined : props.want;
  const show = isShow(title.kind);
  const part = show ? undefined : parts[0];
  const released = part ? releaseDates(part) : [];
  // A film's pieces share its one Part, so one judgment.
  const held = show ? undefined : files[0];
  return (
    <dl className="facts">
      {headWant ? (
        <>
          <dt>State</dt>
          <dd className="film-state">
            <WantWord want={headWant} state={summary.want_state} kind={title.kind} />
            {/* Not out yet, a Want's line that names the out date stands for it. */}
            {part && (part.out || !linesOutDate(headWant)) && <ReleaseDate part={part} />}
            <FilesNotFound summary={summary} />
            {part?.state === "skipped" && onWant && (
              <button type="button" onClick={onWant}>
                Want
              </button>
            )}
          </dd>
        </>
      ) : show ? (
        <>
          <dt>State</dt>
          <dd>
            <ShowState summary={summary} />
            <FilesNotFound summary={summary} />
          </dd>
        </>
      ) : (
        part && (
          <>
            <dt>State</dt>
            <dd className="film-state">
              <PartWord
                part={part}
                download={downloads.find((d) => d.part_ids.includes(part.id))}
                gone={gone}
                upgrade={upgrades.get(part.id)}
                broken={notWhole(summary)}
              />
              <ReleaseDate part={part} />
              <UpgradeRelease upgrade={upgrades.get(part.id)} />
              <FilesNotFound summary={summary} />
              {part.state === "skipped" && onWant && (
                <button type="button" onClick={onWant}>
                  Want
                </button>
              )}
            </dd>
          </>
        )
      )}
      {show && parts.length > 0 && (
        <>
          <dt>Episodes</dt>
          <dd>
            {/* "episodes", as on a season's head (#1863). */}
            {countsWords(
              {
                ...(headWant?.matched ? headWant.progress : restOf(summary)),
                available: summary.parts_available,
                parts: summary.parts_out_all,
              },
              "episode",
              headWant ? WANT_STATE_LABEL[headWant.state] : titleState(summary).word,
            )}
          </dd>
        </>
      )}
      {show && summary.bytes > 0 && (
        <>
          <dt>Size</dt>
          <dd>{sizeLabel(summary.bytes)}</dd>
        </>
      )}
      {released.length > 0 && (
        <>
          <dt>Released</dt>
          <dd>
            {released.join(" · ")}
            {part && <OutFromCinema part={part} />}
          </dd>
        </>
      )}
      <dt>Media path</dt>
      <dd>
        <MediaPathValue title={title} />
      </dd>
      <dt>Profile</dt>
      <dd>
        <ProfileSetting
          current={title.profile_id}
          onChoose={(profile_id) => call<TitleSetOutput>("title_set", { title_id: title.id, profile_id })}
          minutes={spanMinutes(part?.running)}
          beside={held && <UpgradePill file={held} profiled={!title.never_upgrade && title.profile_id != null} />}
        />
      </dd>
      <dt>Never upgrade</dt>
      <dd>
        <NeverUpgrade
          on={title.never_upgrade}
          onSet={(never_upgrade) => call<TitleSetOutput>("title_set", { title_id: title.id, never_upgrade })}
        />
      </dd>
      {show && offersNewEpisodes(title.status) && (
        <>
          <dt>New episodes</dt>
          <dd>
            <NewEpisodes title={title} want={props.want} downloads={downloads} onAsk={onAsk} />
          </dd>
        </>
      )}
    </dl>
  );
}

/**
 * The Want's word and line as the Wants page reads them. #1198: `title_get` serves neither in full. Its served
 * `state` keys the read, so a Download's new word, which re-reads only `title_get`, moves it too.
 */
function WantWord({ want, state, kind }: { want: Want; state: WantState | null; kind: Kind }) {
  const loaded = useLoad(
    `want_get:${want.id}:${state}`,
    () => call<WantGetOutput>("want_get", { want_id: want.id }),
    (change) =>
      change.kind === "event" ? change.event.name !== "feed_gap" : change.kind === "nudge" && change.nudge.name === "job",
  );
  const detail = loaded.status === "ready" ? loaded.value.want : undefined;
  return (
    <span className="state-lines">
      <span>
        <WantPill state={detail?.state ?? state ?? want.state} kind={kind} to={`/wants/${want.id}`} />
      </span>
      {detail && <WantLine want={detail} />}
    </span>
  );
}

/** The Media path its files are in, or the one a Want would place them in. */
export function MediaPathValue({ title }: { title: Title }) {
  const loaded = useLoad(
    `placement_explain:${title.id}:${title.tags.join(",")}`,
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed")
    return loaded.error.kind === "not_found" ? (
      <Link to="/settings/library">No Library</Link>
    ) : (
      <ErrorBox error={loaded.error} />
    );
  if (!loaded.value.choice) return <Link to="/settings/library">None</Link>;
  const { media_path_id, path } = loaded.value.choice;
  return (
    <>
      <Link to={mediaPathPage(media_path_id)}>{media_path_id}</Link> <code className="muted">{path}</code>
    </>
  );
}

/**
 * The Want's `future`. Without a Want, or with a canceled one, turning it on asks. Off when it
 * is all the Want asks cancels the Want, after the confirm a season's switch shows.
 */
function NewEpisodes(props: {
  title: Title;
  want: TitleGetOutput["want"];
  downloads: DownloadProgress[];
  onAsk?: (scope: Scope) => void;
}) {
  const { title, want, downloads, onAsk } = props;
  const action = useAction();
  const confirm = useConfirm();
  const [wanted, setWanted] = useState<boolean>();
  const future = want?.scope.future ?? false;
  // The box shows the click at once, and the server's value once it answers or refuses.
  useEffect(() => setWanted(undefined), [future, action.error]);
  const toggle = (on: boolean) => {
    if (asks(want)) {
      if (on) onAsk?.({ selection: { seasons: [], parts: [] }, future: true });
      return Promise.resolve(false);
    }
    setWanted(on);
    const scope = { ...want.scope, future: on };
    return action.run(
      (): Promise<unknown> =>
        scopeIsEmpty(scope)
          ? call<Want>("want_cancel", { want_id: want.id })
          : call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope }),
      confirm.done,
    );
  };
  const cancels = !asks(want) && scopeIsEmpty({ ...want.scope, future: false });
  return (
    <>
      {confirm.asking ? (
        <CancelWantConfirm title={title} downloads={downloads} busy={action.pending} onBack={confirm.back} onCancel={() => toggle(false)} />
      ) : (
        <label className="check">
          <Switch
            ref={confirm.opener}
            on={wanted ?? future}
            label="Get new episodes"
            disabled={action.pending || (asks(want) && !onAsk)}
            onChange={(on) => (cancels && !on ? confirm.ask(true) : toggle(on))}
          />
          <span>Get new episodes</span>
        </label>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Search now for a held file the Profile wants better than (#640). */
function SearchBetter({ title, parts }: { title: Title; parts: Part[] }) {
  const loaded = useLoad(
    `want_search:plan:${title.id}`,
    () => call<WantSearchOutput>("want_search", { title_id: title.id, plan: true }),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "job") ||
      (change.kind === "event" &&
        (named(change.event).titles.includes(title.id) || change.event.name === "config_applied")),
  );
  const action = useAction();
  if (loaded.status !== "ready") return null;
  const partIds = loaded.value.part_ids;
  const better = parts.some((part) => part.state === "available" && partIds.includes(part.id));
  if (!better) return null;
  return (
    <div className="actions">
      <button
        type="button"
        disabled={action.pending}
        onClick={() => action.run(() => call<WantSearchOutput>("want_search", { title_id: title.id }))}
      >
        Search now
      </button>
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** Says what removing does to the files and its Want, from `title_remove`'s plan, before it happens. */
function Remove({ title, wanted }: { title: Title; wanted: boolean }) {
  const confirm = useConfirm<TitleRemoveOutput>();
  const plan = confirm.asking;
  const action = useAction();
  const busy = action.pending;
  const error = action.error;
  const ask = () =>
    action.run(() => call<TitleRemoveOutput>("title_remove", { title_id: title.id, plan: true }), confirm.ask);
  // A refused apply closes the confirm, so "Remove…" plans again.
  const apply = (shown: TitleRemoveOutput) =>
    action.run(
      () =>
        call<TitleRemoveOutput>("title_remove", {
          title_id: title.id,
          deletes_files: shown.deletes_files,
        }).catch((e: unknown) => {
          confirm.done();
          throw e;
        }),
      () => {
        say({ word: REMOVED_LABEL, ...titleNamed(title) });
        navigate("/");
      },
    );
  return (
    <div className="remove">
      {plan ? (
        <Confirm as="div" back="Keep it" busy={busy} onBack={confirm.back}>
          Remove {nameAndYear(title.name, title.year)}?{" "}
          {plan.files === 0
            ? "No files on disk."
            : plan.deletes_files
              ? `Deletes ${countOf(plan.files, "file")} from disk.`
              : `${countOf(plan.files, "file")} ${plan.files === 1 ? "stays" : "stay"} on disk; scans skip ${plan.files === 1 ? "it" : "them"}.`}{" "}
          {wanted && "Its Want is canceled. "}
          {plan.kept.length > 0 && (
            <>
              Kept, shared with others:
              <ul>
                {plan.kept.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            </>
          )}
          <button type="button" className="danger" disabled={busy} onClick={() => apply(plan)}>
            {busy ? "Removing…" : plan.deletes_files && plan.files > 0 ? "Remove and delete files" : "Remove"}
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" className="danger" disabled={busy} onClick={ask}>
          Remove…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </div>
  );
}

/** The film's file paths and its Download. */
function Film(props: { titleId: string; parts: Part[]; files: TitleFile[]; downloads: DownloadProgress[]; jobs: Job[] }) {
  const { titleId, parts, files, downloads, jobs } = props;
  const part = parts[0];
  const download = part && downloads.find((d) => d.part_ids.includes(part.id));
  if (!download && files.length === 0) return null;
  return (
    <section className="panel">
      <h2>{files.length === 0 ? "Download" : files.length > 1 ? "Files" : "File"}</h2>
      {download && <RunningDownload titleId={titleId} jobs={jobs} download={download} />}
      {files.length > 0 && <Files files={files} />}
      {files.length > 0 && <ExtraVideos files={files} />}
    </section>
  );
}

/** Files whose format Bowerbird cannot read: it never saw inside them (#261). */
function Unchecked({ files }: { files: TitleFile[] }) {
  const unchecked = files.filter((file) => file.unchecked != null);
  if (unchecked.length === 0) return null;
  return (
    <section className="panel">
      <h2>Unchecked</h2>
      <table className="data">
        <tbody>
          {unchecked.map((file) => (
            <tr key={file.id}>
              <td>
                <code>{file.path}</code>
              </td>
              <td className="muted">{uncheckedLabel(file)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** Other videos the last scan found beside the film's file and left alone. */
function ExtraVideos({ files }: { files: TitleFile[] }) {
  // Each folder once: a film's pieces share theirs.
  const folders = new Map<string, { media_path_id: string; under: string }>();
  for (const file of files) {
    const slash = file.path.lastIndexOf("/");
    if (slash < 0) continue;
    const under = file.path.slice(0, slash);
    folders.set(`${file.media_path_id}/${under}`, { media_path_id: file.media_path_id, under });
  }
  const loaded = useLoad(
    `library_unmatched:extra:${[...folders.keys()].join("|")}`,
    () =>
      Promise.all(
        [...folders.values()].map((folder) =>
          call<LibraryUnmatchedOutput>("library_unmatched", { ...folder, reasons: ["extra_video"], limit: 500 }),
        ),
      ),
    (change) => change.kind === "event" && change.event.name === "library_scanned",
  );
  if (loaded.status !== "ready") return null;
  const skipped = loaded.value.flatMap((page) => page.items);
  if (skipped.length === 0) return null;
  return (
    <>
      <h3>Not used</h3>
      <table className="data">
        <tbody>
          {skipped.map((unmatched) => (
            <tr key={`${unmatched.media_path_id}/${unmatched.path}`}>
              <td>
                <code>{unmatched.path}</code>
              </td>
              <td className="muted">{UNMATCHABLE_SHORT[unmatched.reason]}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

/** "3 not found" beside the state while a refused scan left files missing. */
function FilesNotFound({ summary }: { summary: TitleSummary }) {
  const label = notFoundLabel(summary.title.kind, summary.not_found);
  return label ? <span className="muted"> {label}</span> : null;
}

/** A show nobody wants as a whole: the word its Library card shows, from the same counts. */
function ShowState({ summary }: { summary: TitleSummary }) {
  const state = titleState(summary);
  return <span className={pillClass(state.tone)}>{state.word}</span>;
}

/** Seasons that hold and want nothing, as one row that opens to theirs. */
function Folded({ seasons, children }: { seasons: TitleSeason[]; children: ReactNode }) {
  const numbers = seasons.flatMap((group) => (group.season == null ? [] : [group.season]));
  const regular = seasons.filter((group) => group.season != null && group.season !== 0);
  // The Episodes line's basis, so the folded row and the open seasons add up to it.
  const episodes = regular.reduce((sum, group) => sum + group.parts_out_all, 0);
  // Specials sit outside that basis until wanted (ui.md), so they are counted apart.
  const specials = seasons.find((group) => group.season === 0)?.parts_total ?? 0;
  return (
    <details className="season folded">
      <summary>
        <h2>{seasonsLabel(numbers)}</h2>
        <span className="count">
          {[
            regular.length > 0 && countOf(regular.length, "season"),
            episodes > 0 && countOf(episodes, "episode"),
            specials > 0 && countOf(specials, "special"),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </summary>
      {children}
    </details>
  );
}

type EpisodeProps = {
  filesByPart: Map<string, TitleFile[]>;
  downloadByPart: Map<string, DownloadProgress>;
  gone: Map<string, string>;
  upgrades: Map<string, Job>;
  onPick?: (at: PickAt) => void;
};

function Season(
  props: EpisodeProps & {
    title: Title;
    group: TitleSeason;
    open: boolean;
    wanted: boolean;
    /** Set when switching the season off cancels the Want: the Downloads its confirm names. */
    cancels?: DownloadProgress[];
    onWant?: (target: { season: number; number?: number }) => Asked;
  },
) {
  const { title, group, open, wanted, cancels, onWant, ...episodes } = props;
  const titleId = title.id;
  const [opened, setOpened] = useState(open);
  const parts = group.parts;
  const count = (state: PartState) => parts?.filter((part) => part.state === state).length ?? 0;
  const season = group.season;
  const want = season != null && onWant ? (number?: number) => onWant({ season, number }) : undefined;
  const frames = parts && framesOf(parts.map((part) => FRAME_OF[part.state]));
  return (
    <details className="season" open={open} onToggle={(event) => setOpened(event.currentTarget.open)}>
      <summary>
        <h2>{seasonLabel(season)}</h2>
        {want && (
          <SeasonSwitch title={title} label={`Want ${seasonLabel(season)}`} on={wanted} cancels={cancels} onClick={() => want()} />
        )}
        {season != null && episodes.onPick && group.parts_out_all > 0 && (
          // Inside <summary>, a click would also fold the season.
          <button
            type="button"
            className="season-pick"
            onClick={(event) => {
              event.preventDefault();
              episodes.onPick?.({ season });
            }}
          >
            {RELEASE_CHOICE_LABEL.pick}
          </button>
        )}
        <span className="count">
          {seasonWords(group)}
          {group.bytes > 0 && ` · ${sizeLabel(group.bytes)}`}
        </span>
        {parts && frames ? (
          <span className="strip">
            <Frames
              frames={frames}
              labels={
                frames.length <= LABELED_FRAMES ? parts.map((part) => (part.number == null ? "" : String(part.number))) : undefined
              }
            />
          </span>
        ) : (
          parts && (
            <Bar
              held={group.parts_out_all > 0 ? group.parts_available / group.parts_out_all : 0}
              fetching={group.parts_out_all > 0 ? (count("downloading") + count("processing")) / group.parts_out_all : 0}
            />
          )
        )}
      </summary>
      {parts ? (
        <Episodes parts={parts} want={want} {...episodes} />
      ) : (
        opened &&
        season != null && <SeasonParts titleId={titleId} season={season} want={want} {...episodes} />
      )}
    </details>
  );
}

/**
 * Whether the Want takes a season whole. Shows the click at once and the server's value once
 * it answers; a click that only opens the Add dialog changes nothing yet. Off that `cancels`
 * the Want asks first, as the Want page's Cancel does.
 */
function SeasonSwitch(props: { title: Title; label: string; on: boolean; cancels?: DownloadProgress[]; onClick: () => Asked }) {
  const { title, label, on, cancels, onClick } = props;
  const action = useAction();
  const confirm = useConfirm();
  const [clicked, setClicked] = useState<boolean>();
  useEffect(() => setClicked(undefined), [on, action.error]);
  const click = (next: boolean) => {
    const asking = onClick();
    if (!asking) return Promise.resolve(false);
    setClicked(next);
    return action.run(() => asking, confirm.done);
  };
  return (
    // Inside <summary>, a click would also fold the season. A label click is let through: the label, not the summary, takes
    // the activation, and canceling it would not reach the switch.
    <span
      className="season-want"
      onClick={(event) => {
        if (!(event.target instanceof Element && event.target.closest("label"))) event.preventDefault();
      }}
    >
      {confirm.asking ? (
        <CancelWantConfirm title={title} downloads={cancels ?? []} busy={action.pending} onBack={confirm.back} onCancel={() => click(false)} />
      ) : (
        <label className="check">
          <Switch
            ref={confirm.opener}
            on={clicked ?? on}
            label={label}
            disabled={action.pending}
            onChange={(next) => (cancels && !next ? confirm.ask(true) : click(next))}
          />
          <span>Want</span>
        </label>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </span>
  );
}

/** The call a click made, or nothing when it opened the Add dialog. */
type Asked = Promise<unknown> | undefined;

type WantPart = (number?: number) => Asked;

/** A season `title_get` served without its Parts: read once it opens. */
function SeasonParts(props: EpisodeProps & { titleId: string; season: number; want?: WantPart }) {
  const { titleId, season, ...rest } = props;
  const loaded = useLoad(
    `title_get:${titleId}:season:${season}`,
    () => call<TitleGetOutput>("title_get", { title_id: titleId, seasons: [season] }),
    touchesTitle,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const parts = loaded.value.seasons.find((group) => group.season === season)?.parts ?? [];
  return <Episodes {...rest} parts={parts} filesByPart={byPart(loaded.value.media_files)} />;
}

function byPart(files: TitleFile[]): Map<string, TitleFile[]> {
  const filesByPart = new Map<string, TitleFile[]>();
  for (const file of files) {
    filesByPart.set(file.part_id, [...(filesByPart.get(file.part_id) ?? []), file]);
  }
  return filesByPart;
}

function Episodes(props: EpisodeProps & { parts: DatedPart[]; want?: WantPart }) {
  const { parts, filesByPart, downloadByPart, gone, upgrades, want, onPick } = props;
  const action = useAction();
  const ask = (number: number) => {
    const asking = want?.(number);
    if (asking) action.run(() => asking);
  };
  return (
    <>
      {action.error && <ErrorBox error={action.error} />}
      <ColumnTable columns={EPISODE_COLUMNS} className="episodes">
        <tbody>
          {parts.map((part) => {
            const download = part.state === "downloading" ? downloadByPart.get(part.id) : undefined;
            const files = filesByPart.get(part.id) ?? [];
            const upcoming = !part.out;
            const name = part.name == null ? undefined : episodeName(part.name);
            return (
              <tr key={part.id} className={part.state === "skipped" ? "off" : upcoming ? "upcoming" : undefined}>
                <td className="code">{episodeCode(part.season, part.number)}</td>
                <td className="name">
                  <span title={name}>{name}</span>
                </td>
                <td className="state">
                  <PartWord part={part} download={download} gone={gone} upgrade={upgrades.get(part.id)} />
                </td>
                {/* A column each, beside the state: a button stays put whether or not the other is there. */}
                <td className="act">
                  {want && part.state === "skipped" && part.number != null && (
                    <button type="button" disabled={action.pending} onClick={() => part.number != null && ask(part.number)}>
                      Want
                    </button>
                  )}
                </td>
                <td className="act">
                  {onPick && part.out && part.season != null && part.number != null && (
                    <button type="button" onClick={() => onPick({ season: part.season ?? undefined, episode: part.number ?? undefined })}>
                      {RELEASE_CHOICE_LABEL.pick}
                    </button>
                  )}
                </td>
                <td className="value">
                  {download ? (
                    <InClient download={download} />
                  ) : files.length > 0 ? (
                    <>
                      {files.map((file) => (
                        <span key={file.id} className="file">
                          {fileLabel(file)}
                          <Help text={fileHover(file)} about={fileLabel(file)} />
                          {file.unchecked && ` · ${UNCHECKED_WORD[file.unchecked]}`}
                          {file.not_found && " · not found"}
                        </span>
                      ))}
                      <UpgradeRelease upgrade={upgrades.get(part.id)} />
                    </>
                  ) : (
                    <ReleaseDate part={part} />
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </ColumnTable>
    </>
  );
}

/** Code, name, state, Want, Pick release, file or date: every season of every show on one grid. Season
 * head widths are `.season > summary` in style.css; below 900 px episodes stack instead. */
const EPISODE_COLUMNS: Columns = { name: "episodes", widths: ["6.5rem", null, "9.5rem", "5.5rem", "8.5rem", "24%"] };

const FRAME_OF: Record<PartState, Frame> = {
  available: "held",
  downloading: "fetching",
  processing: "fetching",
  searching: "wanted",
  missing: "wanted",
  needs_help: "wanted",
  unreleased: "upcoming",
  skipped: "off",
};

/** Each Part whose file went, to its `file_gone` Warning. */
function goneParts(warnings: Warning[]): Map<string, string> {
  const gone = new Map<string, string>();
  for (const warning of warnings) for (const part of warning.parts) gone.set(part.id, warning.id);
  return gone;
}

/** Gone, opening the Warning, while its file is gone and nobody wants it again; a held Part's running upgrade
 * in its stead; Unsure beside Missing. */
function PartWord(props: {
  part: DatedPart;
  download?: DownloadProgress;
  gone: Map<string, string>;
  upgrade?: Job;
  broken?: { word: string; tone: Tone };
}) {
  const { part, download, gone, upgrade, broken } = props;
  if (upgrade) return <UpgradeWord job={upgrade} />;
  const warning = part.state === "skipped" ? gone.get(part.id) : undefined;
  if (warning) {
    return (
      <Link to={`/settings/warnings/${warning}`} className="pill pill-trouble">
        {GONE_LABEL}
      </Link>
    );
  }
  if (broken && part.state === "available") return <span className={pillClass(broken.tone)}>{broken.word}</span>;
  if (part.unsure && part.state === "missing") {
    return (
      <>
        <PartPill part={part} download={download} />
        {" · "}
        <span className={pillClass("off")}>{UNSURE_LABEL}</span>
      </>
    );
  }
  return <PartPill part={part} download={download} />;
}

/** An upgrade's word, as Activity's, with its percent while the client downloads it. */
function UpgradeWord({ job }: { job: Job }) {
  useNow();
  const download = job.download && liveDownload(job.download);
  const { word, tone } = jobWord(job, download);
  const label = job.stage === "fetch" && download ? downloadsLabel([download]) : word;
  return <span className={pillClass(tone)}>{label}</span>;
}

function UpgradeRelease({ upgrade }: { upgrade?: Job }) {
  if (!upgrade?.release_name) return null;
  return <ReleaseName name={upgrade.release_name} className="muted" />;
}

/** An episode row's share of a Download, whose bar is in the panel above the seasons. */
function InClient({ download }: { download: DownloadProgress }) {
  useNow();
  return <span>{inClientWords(liveDownload(download))}</span>;
}

/**
 * When it is out, by the server's day: an episode the day after it airs. Not shown once held or on
 * its way: `out` is then true whatever the dates.
 */
function ReleaseDate({ part }: { part: DatedPart }) {
  const heldOrOnItsWay = part.state === "available" || part.state === "downloading" || part.state === "processing";
  if (!part.out_date || heldOrOnItsWay) return null;
  const episode = part.season != null;
  const word = episode && !part.out ? "Airs " : part.state === "unreleased" ? "" : "Out ";
  return (
    <span className="muted">
      {" "}
      {word}
      {/* `out_date` is the day after airing, unless the source gave no air date. */}
      {dateLabel(episode && !part.out ? (part.release_dates.air ?? part.out_date) : part.out_date)}
    </span>
  );
}

/** Each file's quality, size, what its headers say, when it came in and where it is. */
function Files({ files }: { files: TitleFile[] }) {
  return (
    <table className="data file-facts stack">
      <thead>
        <tr>
          <th>Quality</th>
          <th className="num">Size</th>
          <th className="num">Runtime</th>
          <th className="num">Picture</th>
          <th className="num">Bitrate</th>
          <th>Container</th>
          <th>Added</th>
        </tr>
      </thead>
      {files.map((file) => {
        const { runtime, picture, bitrate } = headerLabels(file);
        const quality = [qualityLabel({ ...file.quality, size: null }), revisionWord(file.revision)];
        return (
          <tbody key={file.id}>
            <tr>
              <td data-label="Quality">{quality.filter(Boolean).join(", ")}</td>
              <td data-label="Size" className="num">
                {sizeLabel(file.bytes)}
              </td>
              <td data-label="Runtime" className="num">
                {runtime}
              </td>
              <td data-label="Picture" className="num">
                {picture}
              </td>
              <td data-label="Bitrate" className="num">
                {bitrate}
              </td>
              <td data-label="Container">{containerLabel(file.path)}</td>
              <td data-label="Added">{dateLabel(file.added_at)}</td>
            </tr>
            {/* Its own row: in a column, a long path squeezes to one letter a line at 390 px. */}
            <tr className="file-path">
              <td colSpan={7}>
                <code>{file.path}</code>
                {file.not_found && <span className="muted"> {NOT_FOUND}</span>}
              </td>
            </tr>
          </tbody>
        );
      })}
    </table>
  );
}

/** An episode file's facts behind its question mark: where it is, what its headers say, when it came in, and Upgrade while one is searched for. */
function fileHover(file: TitleFile): string {
  const { runtime, picture } = headerLabels(file);
  const upgrade = file.wants_better ? "Upgrade" : undefined;
  return [file.path, runtime, picture, dateLabel(file.added_at), upgrade].filter(Boolean).join(" · ");
}

/** How the Title's Profile judges a held film; its Level, or why it meets none, behind a question mark. */
function UpgradePill({ file, profiled }: { file: TitleFile; profiled: boolean }) {
  const judged = upgradeWord(file, profiled);
  if (!judged) return null;
  return (
    <>
      <span className="pill">{judged.word}</span>
      <Help text={judged.help} about={judged.word} />
    </>
  );
}

const RELEASES: [keyof DatedPart["release_dates"], string][] = [
  ["cinema", "Cinema"],
  ["digital", "Digital"],
  ["physical", "Disc"],
];

/** With only a cinema date, the out date under State is counted from it (`ReleaseDates::out_day`); unsaid, the film reads released and not out at once (#1907). */
function OutFromCinema({ part }: { part: DatedPart }) {
  const { cinema, digital, physical } = part.release_dates;
  if (part.out || !cinema || digital || physical) return null;
  return (
    <>
      {" "}
      <Help text="No digital or disc date yet: out date set from cinema" about="Released" />
    </>
  );
}

/** A film's release dates, as "Cinema 26 Jun 2019". */
function releaseDates(part: DatedPart): string[] {
  return RELEASES.flatMap(([key, label]) => {
    const date = part.release_dates[key];
    return date ? [`${label} ${dateLabel(date)}`] : [];
  });
}
