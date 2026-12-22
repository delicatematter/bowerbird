import { Fragment, useEffect, useState, type ReactNode } from "react";
import { call } from "../api";
import {
  Empty,
  Bar,
  Frames,
  ErrorBox,
  Loading,
  NotFound,
  PartPill,
  StatePill,
  WantLine,
  WantPill,
  useAction,
  useChoices,
  useLoad,
  type Loaded,
  ReleaseName,
  When,
} from "../common";
import { RunningDownload } from "../cancel-download";
import { CancelWantConfirm } from "../cancel-want";
import { liveDownload, named, touchesTitle, useNow, type LiveMessage } from "../live";
import { Link } from "../router";
import { sayChanged, wantNamed, type Saved } from "../notice";
import { AddDialog, SearchButton, addWant, type Pick } from "../search";
import { episodesOf, offersNewEpisodes } from "../scope";
import { asked, asks, scopeIsEmpty, seasonInScope, seasonToggled, showClick } from "../scope-adding";
import type {
  FileAt,
  FileCopy,
  MatchAttempt,
  TaskAddOutput,
  TitleListOutput,
  TitleRefreshOutput,
  WarningListOutput,
  DatedPart,
  DownloadProgress,
  LibraryUnmatchedOutput,
  Part,
  PartState,
  Scope,
  Title,
  TitleFile,
  TitleGetOutput,
  TitleSeason,
  TitleSummary,
  TitleSetOutput,
  Job,
  Kind,
  Want,
  WantState,
  WantRescopeOutput,
  Warning,
} from "../types";
import {
  UNCHECKED_WORD,
  UNMATCHABLE_SHORT,
  WANT_STATE_LABEL,
  PART_STATE_LABEL,
  WANTED_LABEL,
  containerLabel,
  dateLabel,
  partDateLabel,
  headerLabels,
  trackLines,
  heldHdrLabel,
  momentLabel,
  revisionWord,
  spanMinutes,
  upgradeWord,
  capitalized,
  wantLabel,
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
  partWord,
  countOf,
  countsWords,
  inClientWords,
  restOf,
  seasonWords,
  GONE_LABEL,
  REMOVED_LABEL,
  UNSURE_LABEL,
  qualityLabel,
  seasonLabel,
  seasonsLabel,
  sizeLabel,
  newestFirst,
  titleState,
  notWhole,
  type Tone,
  INCOMPLETE_WORD,
  LENGTH_LABEL,
  NOT_FOUND,
  NO_MATCH_LABEL,
  notFoundLabel,
  nameAndYear,
  RECOGNIZED_BY,
  RELEASE_CHOICE_LABEL,
  linesOutDate,
  shownError,
} from "../words";
import type { PickAt } from "../release-pick";
import { TitlePick, partsOf, useSeasonRead } from "../title-pick";
import { levelLabel } from "../profile-levels";
import { ProfileSetting } from "../profile-select";
import { SavedSwitch } from "../saved-switch";
import { type Frame, framesOf, LABELED_FRAMES } from "../frames";
import { AttemptPick, picksChanged } from "../unmatched";
import { FileCopies, keepChange } from "../file-copies";
import { duplicateOf } from "../organizer";
import { isWantable } from "../rematch";
import { History } from "./TitleHistory";
import { WantFileAgain, wantableAgain } from "./Warnings";
import { Help, tipText } from "../help";
import { TrackerName, useNames, type Names } from "../tracker-names";
import { Switch } from "../switch";
import { ColumnTable, type Columns } from "../columns";
import { useConfirm } from "../confirm";
import { HeadActions, HeadPanels, SearchFacts, MediaPathValue, TitleHead, useAttempt, useWantDetail, type HeadPanel } from "../title-head";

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
  const [panel, setPanel] = useState<HeadPanel>();
  const adding = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  const { title, seasons, media_files: files, want, downloads, jobs, upgrades: upgraded, file_gone: fileGone, file_incomplete: fileIncomplete, file_longer: fileLonger } = loaded.value;
  const show = isShow(title.kind);
  const gone = goneParts(fileGone);
  const again = wantableAgain(fileIncomplete);
  const parts = seasons.flatMap((group) => group.parts ?? []);
  const held = parts.flatMap(({ season, number, state }) =>
    season != null && number != null && state === "available" ? [{ season, number }] : [],
  );
  const pick: Pick = { kind: title.kind, name: title.name, year: title.year ?? undefined, ids: title.ids, poster: title.poster };
  const wantable = isWantable(title);
  const wantedSeason = (group: TitleSeason) => !!want && group.season != null && seasonInScope(want.scope, group.season);
  const askable = wantable && asks(want);
  const onPick = wantable ? (pick: PickAt) => setPanel({ pick }) : undefined;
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
    // A Shadow choice shows only on Compare: the Part reads as it would without it (#3079).
    if (job && !job.shadowed_at) upgrades.set(part_id, job);
  }

  const filmMinutes = spanMinutes(parts[0]?.running);
  // A show draws it under the season or episode that asked (#1885); its head button, above the seasons.
  const picking = panel && "pick" in panel ? panel.pick : undefined;
  const pickPanel = picking && <TitlePick key={JSON.stringify(picking)} title={title} parts={parts} at={picking} onClose={() => setPanel(undefined)} />;

  const addDialog = asking && (
    <AddDialog
      pick={pick}
      scope={asking.scope}
      profileId={title.profile_id ?? undefined}
      holdsFiles={files.length > 0}
      held={held}
      adding={adding.pending}
      error={adding.error}
      onAdd={(chosen, profileId, scope, mediaPathId, tags, releaseName) => {
        let added: Saved = false;
        return adding
          .run(
            () => addWant(chosen, profileId, scope, mediaPathId, tags, releaseName),
            ({ want }) => {
              added = wantNamed(want);
              setAsking(undefined);
            },
          )
          .then(() => added);
      }}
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
          <SearchButton>Search films and shows</SearchButton>
        )}
        {addDialog}
      </Empty>
    );
  }

  return (
    <article>
      <TitleHead
        title={title}
        minutes={filmMinutes}
        lead={!want && <Unmatched title={title} />}
        actions={
          <HeadActions title={title} want={want} wantState={loaded.value.want_state} parts={parts} downloads={downloads} panel={panel} onPanel={setPanel} />
        }
        panel={<HeadPanels title={title} want={want} files={files} panel={panel} onPanel={setPanel} />}
        facts={
          <Facts
            summary={loaded.value}
            want={want}
            parts={parts}
            files={files}
            gone={gone}
            again={again}
            upgrades={upgrades}
            onWant={askable ? () => setAsking({}) : undefined}
            onAsk={askable ? (scope) => setAsking({ scope }) : undefined}
          />
        }
      />

      {(!want || !want.matched) && <Identify title={title} />}
      {picking && (!show || picking.season == null) && pickPanel}

      {addDialog}

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes" />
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
                  again={again}
                  upgrades={upgrades}
                  wantAsks={asks(want)}
                  open={group === opened}
                  wanted={wantedSeason(group)}
                  cancels={cancels(group)}
                  onWant={onWantOf(group)}
                  onPick={onPick}
                  picking={picking}
                  pickPanel={pickPanel}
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
                    again={again}
                    upgrades={upgrades}
                    wantAsks={asks(want)}
                    open={false}
                    wanted={wantedSeason(group)}
                    cancels={cancels(group)}
                    onWant={onWantOf(group)}
                    onPick={onPick}
                    picking={picking}
                    pickPanel={pickPanel}
                  />
                ))}
              </Folded>
            )}
          </>
        )
      ) : (
        <Film titleId={title.id} parts={parts} files={files} incomplete={fileIncomplete ?? []} longer={fileLonger ?? []} downloads={downloads} jobs={jobs} />
      )}

      <Unchecked files={files} />
      <History title={title} />
    </article>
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
        <StatePill state="needs_pick" label={NO_MATCH_LABEL} />
        <Help tip="title.no_match" about={NO_MATCH_LABEL} />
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
      <Help text={shownError(action.error?.message ?? attempt.reason)} about="Lookup failed" />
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

/** Search and pick the match of a Title that has none; a refused match names the Title it is kept apart from (#3107). */
function Identify({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (!attempt) return null;
  return (
    <section className="panel">
      <AttemptPick attempt={attempt} head={<h2>Match</h2>} lead={<KeptApart title={title} attempt={attempt} />} />
    </section>
  );
}

const keptApartChanged = (titleId: string) => (change: LiveMessage) =>
  picksChanged(change) || (change.kind === "event" && named(change.event).titles.includes(titleId));

/**
 * Same as, for each open `not_merged` naming this Title, with its reason constant; else a pending Want's refusal. Then the
 * pair's files from Library Doctor's `duplicate`: Keep this removes the other Title and closes the Warning (8.48).
 */
function KeptApart({ title, attempt }: { title: Title; attempt: MatchAttempt }) {
  const warnings = useLoad(
    `warning_list:not_merged:${title.id}`,
    () => call<WarningListOutput>("warning_list", attempt.want_id ? { want_id: attempt.want_id } : { limit: 500 }),
    keptApartChanged(title.id),
  );
  const listed = useLoad(
    `title_list:findings:${title.id}`,
    () => call<TitleListOutput>("title_list", { name: title.name, held: true, limit: 20 }),
    keptApartChanged(title.id),
  );
  const pairs = (warnings.status === "ready" ? warnings.value.items : []).filter(
    (warning) => warning.kind === "not_merged" && (warning.title?.id === title.id || (warning.titles ?? []).some((other) => other.id === title.id)),
  );
  const row = listed.status === "ready" ? listed.value.items.find((item) => item.title.id === title.id) : undefined;
  const duplicate = row && duplicateOf(row.findings);
  // Without a Want the head's Lookup failed already shows the reason.
  const refused = attempt.want_id && !attempt.not_found && attempt.candidates.length === 0 && attempt.reason;
  return (
    <>
      {pairs.map((warning) => {
        const other = warning.title?.id === title.id ? warning.titles?.[0] : warning.title;
        if (!other) return null;
        return (
          <p key={warning.id}>
            Same as <Link to={`/titles/${other.id}`}>{nameAndYear(other.name, other.year)}</Link>
            {" · "}
            <code>{warning.kept_apart ?? "kept_apart"}</code>
            <Help tip={`kept_apart.${warning.kept_apart ?? "kept_apart"}`} about={warning.kept_apart ?? "kept_apart"} />
          </p>
        );
      })}
      {pairs.length === 0 && refused && <p className="muted">{shownError(refused)}</p>}
      {duplicate?.files && <KeepOne files={duplicate.files} />}
    </>
  );
}

/** The pair's files, Keep this queuing `file.keep` at once, as the Unmatched tab does. */
function KeepOne({ files }: { files: FileCopy[] }) {
  const [kept, setKept] = useState<FileAt>();
  const keep = useAction();
  const choose = (file: FileCopy) => {
    const at = { media_path_id: file.media_path_id, path: file.path };
    setKept(at);
    keep.run(async () => {
      const answer = await call<TaskAddOutput>("task_add", { changes: [keepChange(files, at)] });
      const refused = answer.items[0]?.refused;
      if (refused) throw new Error(refused);
    });
  };
  return (
    <>
      <FileCopies files={files} kept={kept} onKeep={choose} disabled={keep.pending} />
      {keep.error && <ErrorBox error={keep.error} />}
    </>
  );
}

/** Every fact beside the poster, as on the Want page. */
function Facts(props: {
  summary: TitleSummary;
  want: TitleGetOutput["want"];
  parts: DatedPart[];
  files: TitleFile[];
  gone: Map<string, string>;
  again: Map<string, Warning>;
  upgrades: Map<string, Job>;
  onWant?: () => void;
  onAsk?: (scope: Scope) => void;
}) {
  const { summary, parts, files, gone, again, upgrades, onWant, onAsk } = props;
  const { title, downloads } = summary;
  // BEHAVIORS 1.29.
  const headWant = summary.want_state == null ? undefined : props.want;
  const show = isShow(title.kind);
  const part = show ? undefined : parts[0];
  const released = part ? releaseDates(part) : [];
  // A film's pieces share its one Part, so one judgment.
  const held = show ? undefined : files[0];
  // Keyed as HeadActions keys it, so the page reads the Want once.
  const detail = useWantDetail(props.want, summary.want_state);
  // One season's head says its count already.
  const seasons = new Set(parts.map((each) => each.season)).size;
  const profiled = !title.locked && title.profile_id != null;
  const judged = held && upgradeWord(held, profiled);
  const choices = useChoices();
  const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === title.profile_id) : undefined;
  const level = held?.level != null ? profile?.levels[held.level - 1] : undefined;
  return (
    <div className="title-facts">
      <dl className="facts">
        {headWant ? (
          <>
            <dt>State</dt>
            <dd className="film-state">
              <WantWord want={headWant} state={summary.want_state} kind={title.kind} />
              {/* Not out yet, a Want's line that names the out date stands for it. */}
              {part && (part.out || !linesOutDate(headWant)) && <ReleaseDate part={part} />}
              <FilmWantAgain part={part} again={again} />
              {part?.state === "skipped" && onWant && (
                <button type="button" onClick={onWant}>
                  {wantLabel(true)}
                </button>
              )}
            </dd>
          </>
        ) : show ? (
          <>
            <dt>State</dt>
            <dd>
              <ShowState summary={summary} />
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
                <FilmWantAgain part={part} again={again} />
                {part.state === "skipped" && onWant && (
                  <button type="button" onClick={onWant}>
                    {wantLabel(true)}
                  </button>
                )}
              </dd>
            </>
          )
        )}
        <FilesNotFound summary={summary} />
        {show && seasons > 1 && (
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
        {headWant && detail && <SearchFacts want={detail} parts={parts} />}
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
            </dd>
          </>
        )}
        <dt>Media path</dt>
        <dd>
          <MediaPathValue title={title} />
        </dd>
        <dt>
          Locked <Help about="Locked" tip="title.locked" />
        </dt>
        <dd>
          <SavedSwitch
            label="Locked"
            on={title.locked}
            onSet={(locked) =>
              call<TitleSetOutput>("title_set", { title_id: title.id, locked }).then((changed) => sayChanged(title, changed))
            }
          />
        </dd>
        {show && offersNewEpisodes(title.status) && (
          <>
            <dt>
              New episodes <Help about="New episodes" tip="title.new_episodes" />
            </dt>
            <dd>
              <NewEpisodes title={title} want={props.want} downloads={downloads} onAsk={onAsk} />
            </dd>
          </>
        )}
      </dl>
      {/* Its own column, so its Levels fill the room beside the facts. */}
      <dl className="facts">
        <dt>Profile</dt>
        <dd>
          <ProfileSetting
            title={title}
            current={title.profile_id}
            // None puts a held Title back with no Profile and its Want canceled (BEHAVIORS 2.17).
            onChoose={(profile_id) => call<TitleSetOutput>("title_set", { title_id: title.id, profile_id: profile_id || null })}
            none={summary.parts_available > 0}
            minutes={spanMinutes(part?.running)}
          />
        </dd>
        {held && profiled && (
          <>
            {/* The Level the held file meets, and whether a better one is looked for. */}
            <dt>Level</dt>
            <dd>
              {level ? levelLabel(level) : "None"}
              {judged && (
                <>
                  {" · "}
                  <span className="pill">{judged.word}</span>
                </>
              )}
              <Help
                text={
                  <>
                    <span className="tip-line">{tipText(judged?.word === "Upgrade" ? "title.level_upgrade" : judged?.word === "Top" ? "title.level_top" : "title.level")}</span>
                    {!level && <span className="tip-line">{capitalized((held.unmet ?? "no Level").replace(/^of /, ""))}</span>}
                  </>
                }
                about="Level"
              />
            </dd>
          </>
        )}
      </dl>
    </div>
  );
}

/**
 * The Want's word and line as the Wants page reads them. #1198: `title_get` serves neither in full. Its served
 * `state` keys the read, so a Download's new word, which re-reads only `title_get`, moves it too.
 */
function WantWord({ want, state, kind }: { want: Want; state: WantState | null; kind: Kind }) {
  const detail = useWantDetail(want, state);
  return (
    <span className="state-lines">
      <span>
        <WantPill state={detail?.state ?? state ?? want.state} kind={kind} to={`/wants/${want.id}`} />
      </span>
      {detail && <WantLine want={detail} />}
    </span>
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
        <Switch
          ref={confirm.opener}
          on={wanted ?? future}
          label="Get new episodes"
          busy={action.pending}
          disabled={asks(want) && !onAsk}
          onChange={(on) => (cancels && !on ? confirm.ask(true) : toggle(on))}
        />
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** The film's file paths and its Download. */
function Film(props: { titleId: string; parts: Part[]; files: TitleFile[]; incomplete: Warning[]; longer: Warning[]; downloads: DownloadProgress[]; jobs: Job[] }) {
  const { titleId, parts, files, incomplete, longer, downloads, jobs } = props;
  const part = parts[0];
  const download = part && downloads.find((d) => d.part_ids.includes(part.id));
  if (!download && files.length === 0) return null;
  return (
    <section className="panel file-panel">
      <h2>{files.length === 0 ? "Download" : files.length > 1 ? "Files" : "File"}</h2>
      {download && <RunningDownload titleId={titleId} jobs={jobs} download={download} />}
      {files.length > 0 && <Files files={files} incomplete={incomplete} longer={longer} />}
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
      <table>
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
      <table>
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

/** Its own fact under the state while a refused scan left files missing: "File Not found", "Files 3 not found". */
function FilesNotFound({ summary }: { summary: TitleSummary }) {
  const label = notFoundLabel(summary.title.kind, summary.not_found);
  if (!label) return null;
  return (
    <>
      <dt>{summary.not_found === 1 ? "File" : "Files"}</dt>
      <dd>
        {label} <Help tip="title.not_found" about={label} />
      </dd>
    </>
  );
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
  again: Map<string, Warning>;
  upgrades: Map<string, Job>;
  /** An episode's Want opens the add dialog: the show has no open Want. */
  wantAsks: boolean;
  onPick?: (at: PickAt) => void;
  /** Where Pick Release is open, drawn as `pickPanel` under that season's head or that episode's row. */
  picking?: PickAt;
  pickPanel?: ReactNode;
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
          <SeasonSwitch
            title={title}
            label={`${seasonLabel(season)} ${WANTED_LABEL.toLowerCase()}`}
            on={wanted}
            held={group.parts_out_all > 0 && group.parts_available >= group.parts_out_all}
            cancels={cancels}
            onClick={() => want()}
          />
        )}
        {season != null && episodes.onPick && group.parts_out_all > 0 && (
          // Inside <summary>, a click would also fold the season.
          <button
            type="button"
            className="season-pick"
            aria-label={`${RELEASE_CHOICE_LABEL.pick} ${seasonLabel(season)}`}
            onClick={(event) => {
              event.preventDefault();
              // The panel opens inside the season, which may be closed, as may the row of quiet seasons around it.
              for (let open = event.currentTarget.closest("details"); open; open = open.parentElement?.closest("details") ?? null) {
                open.open = true;
              }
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
              tips={parts.map((part) => `${episodeCode(part.season, part.number)} ${partWord(part)}`)}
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
      {season != null && episodes.picking?.season === season && episodes.picking.episode === undefined && episodes.pickPanel}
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
 * the Want asks first, as the Want page's Cancel does. Off with every episode held it reads In Library (BEHAVIORS 1.25).
 */
function SeasonSwitch(props: { title: Title; label: string; on: boolean; held: boolean; cancels?: DownloadProgress[]; onClick: () => Asked }) {
  const { title, label, on, held, cancels, onClick } = props;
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
            busy={action.pending}
            onChange={(next) => (cancels && !next ? confirm.ask(true) : click(next))}
          />
          <span>{(clicked ?? on) ? WANTED_LABEL : held ? PART_STATE_LABEL.available : PART_STATE_LABEL.skipped}</span>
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
  const loaded = useSeasonRead(titleId, season);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return <Episodes {...rest} parts={partsOf(loaded.value, season)} filesByPart={byPart(loaded.value?.media_files ?? [])} />;
}

function byPart(files: TitleFile[]): Map<string, TitleFile[]> {
  const filesByPart = new Map<string, TitleFile[]>();
  for (const file of files) {
    filesByPart.set(file.part_id, [...(filesByPart.get(file.part_id) ?? []), file]);
  }
  return filesByPart;
}

function Episodes(props: EpisodeProps & { parts: DatedPart[]; want?: WantPart }) {
  const { parts, filesByPart, downloadByPart, gone, again, upgrades, wantAsks, want, onPick, picking, pickPanel } = props;
  const action = useAction();
  const names = useNames();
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
            const picksHere = part.number != null && picking?.season === part.season && picking.episode === part.number;
            return (
              <Fragment key={part.id}>
                <tr className={part.state === "skipped" ? "off" : upcoming ? "upcoming" : undefined}>
                  <td className="code">{episodeCode(part.season, part.number)}</td>
                  <td className="state">
                    <PartWord part={part} download={download} gone={gone} upgrade={upgrades.get(part.id)} />
                  </td>
                  <td className="name">
                    <span title={name}>{name}</span>
                  </td>
                  {/* A column each, beside the state: a button stays put whether or not the other is there. */}
                  <td className="act">
                    {want && part.state === "skipped" && part.number != null && (
                      <button
                        type="button"
                        aria-label={`${wantLabel(wantAsks)} ${episodeCode(part.season, part.number)}`}
                        disabled={action.pending}
                        onClick={() => part.number != null && ask(part.number)}
                      >
                        {wantLabel(wantAsks)}
                      </button>
                    )}
                  </td>
                  <td className="act">
                    {onPick && part.out && part.season != null && part.number != null && (
                      <button
                        type="button"
                        className={picksHere ? undefined : "episode-pick"}
                        aria-label={`${RELEASE_CHOICE_LABEL.pick} ${episodeCode(part.season, part.number)}`}
                        onClick={() => onPick({ season: part.season ?? undefined, episode: part.number ?? undefined })}
                      >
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
                            <Help details text={fileHover(file, names)} about={`${episodeCode(part.season, part.number)} ${fileLabel(file)}`} />
                            {file.unchecked && ` · ${UNCHECKED_WORD[file.unchecked]}`}
                            {file.not_found && " · not found"}
                          </span>
                        ))}
                        <UpgradeRelease upgrade={upgrades.get(part.id)} />
                        <EpisodeWantAgain part={part} again={again} />
                      </>
                    ) : (
                      <ReleaseDate part={part} />
                    )}
                  </td>
                </tr>
                {picksHere && (
                  <tr className="pick-row">
                    <td colSpan={EPISODE_COLUMNS.widths.length}>{pickPanel}</td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </ColumnTable>
    </>
  );
}

/** Code, state, name, Want, Pick Release, file or date: every season of every show on one grid. Season
 * head widths are `.season > summary` in style.css; below 900 px episodes stack instead. */
const EPISODE_COLUMNS: Columns = { name: "episodes", widths: ["6.5rem", "9.5rem", null, "5.5rem", "8.5rem", "24%"] };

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

/** Want it again, beside a film's file that never finished. */
function FilmWantAgain({ part, again }: { part?: DatedPart; again: Map<string, Warning> }) {
  const warning = part && again.get(part.id);
  return warning ? <WantFileAgain warning={warning} /> : null;
}

/** Want it again, beside an episode's file that never finished. */
function EpisodeWantAgain({ part, again }: { part: DatedPart; again: Map<string, Warning> }) {
  const warning = again.get(part.id);
  return warning ? <WantFileAgain warning={warning} about={episodeCode(part.season, part.number)} /> : null;
}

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
  if (heldOrOnItsWay) return null;
  const episode = part.season != null;
  // A film not out has its Not out pill beside it.
  const date = partDateLabel({ episode, out: part.out, out_date: part.out_date, air: part.release_dates.air }, !episode && part.state === "unreleased");
  return date && <span className="muted"> {date}</span>;
}

/**
 * Each file's quality, size, what its headers say, when it came in and where it is.
 * `incomplete` and `longer`: the Title's `file_incomplete` and `file_longer` Warnings, dismissed or not; each names its files by path.
 */
function Files({ files, incomplete, longer }: { files: TitleFile[]; incomplete: Warning[]; longer: Warning[] }) {
  const short = new Set(incomplete.flatMap((warning) => warning.paths));
  const long = new Set(longer.flatMap((warning) => warning.paths));
  return (
    <table className="file-facts stack">
      <thead>
        <tr>
          <th>Quality</th>
          <th className="num">Size</th>
          <th className="num">Runtime</th>
          <th className="num">Picture</th>
          <th>HDR</th>
          <th className="num">Bitrate</th>
          <th>Container</th>
          <th>Added</th>
        </tr>
      </thead>
      {files.map((file) => {
        const { runtime, picture, bitrate } = headerLabels(file);
        const quality = [qualityLabel({ ...file.quality, hdr: null, size: null }), revisionWord(file.revision)];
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
              <td data-label="HDR">{heldHdrLabel(file)}</td>
              <td data-label="Bitrate" className="num">
                {bitrate}
              </td>
              <td data-label="Container">{containerLabel(file.path)}</td>
              <td data-label="Added"><When at={file.added_at} /></td>
            </tr>
            {trackLines(file.tracks).map(({ kind, line }, index) => (
              <tr key={index} className="file-track">
                <td colSpan={8}>
                  <span className="muted">{kind}</span> {line}
                </td>
              </tr>
            ))}
            {/* Its own row: in a column, a long path squeezes to one letter a line at 390 px. */}
            <tr className="file-path">
              <td colSpan={8}>
                <code>{file.path}</code>
                {file.not_found && <span className="muted"> {NOT_FOUND}</span>}
                {short.has(file.path) && !file.unchecked && <span className="muted"> {INCOMPLETE_WORD}</span>}
                {long.has(file.path) && <span className="muted"> {LENGTH_LABEL.longer}</span>}
              </td>
            </tr>
            {originOf(file) && (
              <tr className="file-origin">
                <td colSpan={8}>
                  <FileOrigin file={file} />
                </td>
              </tr>
            )}
          </tbody>
        );
      })}
    </table>
  );
}

/** The Release a file was placed from, else the one it was recognized as. */
const originOf = (file: TitleFile) => (file.release_name ? { ...file, by: undefined } : file.recognized);

/** A file's Release, linked to the Tracker's page for it, what told that it is this one, its Tracker and that Tracker's id for it, when it was grabbed, its info hash and the torrent's own name. */
function FileOrigin({ file }: { file: TitleFile }) {
  const origin = originOf(file);
  if (!origin?.release_name) return null;
  const name = <ReleaseName name={origin.release_name} className="inline" />;
  return (
    <>
      {origin.info_url ? (
        <a href={origin.info_url} target="_blank" rel="noreferrer">
          {name}
        </a>
      ) : (
        name
      )}
      {origin.by && (
        <>
          {" · "}
          <span className="muted">{RECOGNIZED_BY[origin.by]}</span>
        </>
      )}
      {origin.indexer_id && (
        <>
          {" · "}
          <TrackerName id={origin.indexer_id} />
          {origin.site_id && <> {origin.site_id}</>}
        </>
      )}
      {file.grabbed_at && (
        <>
          {" · "}
          <span className="muted">Grabbed</span> <When at={file.grabbed_at} />
        </>
      )}
      {origin.info_hash && (
        <>
          {" · "}
          <span className="muted">Info hash</span> <code>{origin.info_hash}</code>
        </>
      )}
      {file.torrent_name && (
        <>
          {" · "}
          <span className="muted">Torrent</span> <ReleaseName name={file.torrent_name} className="inline" />
        </>
      )}
    </>
  );
}

/** An episode file's facts behind its details mark: where it is, what its headers say, when it came in, Upgrade while one is searched for, and the Release it was placed from. */
function fileHover(file: TitleFile, names: Names): string {
  const { runtime, picture } = headerLabels(file);
  const upgrade = file.wants_better ? "Upgrade" : undefined;
  const facts = [file.path, runtime, picture, heldHdrLabel(file), momentLabel(file.added_at, Date.now()), upgrade].filter(Boolean).join(" · ");
  const grabbed = file.grabbed_at && `Grabbed ${momentLabel(file.grabbed_at, Date.now())}`;
  const from = originOf(file);
  const tracker = from?.indexer_id && [names.tracker(from.indexer_id), from.site_id].filter(Boolean).join(" ");
  const origin = from && [from.release_name, from.by && RECOGNIZED_BY[from.by], tracker, grabbed, from.info_hash && `Info hash ${from.info_hash}`, file.torrent_name && `Torrent ${file.torrent_name}`].filter(Boolean).join(" · ");
  return [facts, origin, ...trackLines(file.tracks).map(({ kind, line }) => `${kind} ${line}`)].filter(Boolean).join("\n");
}

const RELEASES: [keyof DatedPart["release_dates"], string][] = [
  ["cinema", "Cinema"],
  ["digital", "Digital"],
  ["physical", "Disc"],
];

/** A film's release dates, as "Cinema 26 Jun 2019". */
function releaseDates(part: DatedPart): string[] {
  return RELEASES.flatMap(([key, label]) => {
    const date = part.release_dates[key];
    return date ? [`${label} ${dateLabel(date)}`] : [];
  });
}
