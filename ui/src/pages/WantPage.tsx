import { type ReactNode, useEffect, useState } from "react";
import { MAX_PAGE, call, type OperationError } from "../api";
import { RunningDownload } from "../cancel-download";
import { AskAgain, CancelWant } from "../cancel-want";
import { ChoosingTable } from "../choosing";
import { Confirm, useConfirm } from "../confirm";
import {
  Ago,
  ErrorBox,
  KindTag,
  Loading,
  NotFound,
  Poster,
  WantLine,
  WantPill,
  announceChange,
  toOperationError,
  useAction,
  useLoad,
} from "../common";
import { named, useNow } from "../live";
import { Candidates } from "../pick";
import { ProfileSetting } from "../profile-select";
import type { PickAt } from "../release-pick";
import { ReleasePicker, TakeButton, nothingWords, useReleaseList } from "../release-picker";
import { Link, navigate } from "../router";
import { titleNamed } from "../notice";
import { SaveCancel } from "../save-cancel";
import { ScopePicker, ScopePreview, episodesOf, type Episode } from "../scope";
import { scopeIsEmpty } from "../scope-adding";
import type {
  Choosing,
  JobListOutput,
  JobSummary,
  Part,
  Refusal,
  RefusalClearInput,
  RefusalClearOutput,
  RefusalListOutput,
  Scope,
  TitleGetOutput,
  TitleMetadata,
  TitleSearchOutput,
  Want,
  WantDetail,
  WantGetOutput,
  WantMatchOutput,
  WantRescopeOutput,
  WantSearchOutput,
  WantSetOutput,
  WarningListOutput,
} from "../types";
import {
  DOWNLOAD_WORDS,
  RELEASE_CHOICE_LABEL,
  WANT_STATE_LABEL,
  countOf,
  countsWords,
  dateLabel,
  endedReason,
  episodeCode,
  episodesLabel,
  isShow,
  nameAndYear,
  partNumbers,
  scopeLabel,
  seasonLabel,
  shortTimeLabel,
  spanMinutes,
  timeLabel,
  untilLabel,
  withoutYear,
} from "../words";
import { offers } from "../want-actions";
import { MediaPathValue, TagEditor, touchesTitle } from "./TitlePage";
import { WarningItem } from "./Warnings";

/**
 * A Want: what it is after, how far it got, and what can change.
 */
export function WantPage({ wantId }: { wantId: string }) {
  const [notice, setNotice] = useState<string>();
  const loaded = useLoad(
    `want:${wantId}`,
    async () => {
      // Every Part: changing the Scope offers the skipped ones too.
      const { want, seasons } = await call<WantGetOutput>("want_get", { want_id: wantId, skipped: true });
      const [title, { items: warnings }] = await Promise.all([
        call<TitleGetOutput>("title_get", { title_id: want.title.id, held_or_wanted: true }),
        call<WarningListOutput>("warning_list", { want_id: wantId }),
      ]);
      return { want, seasons, title, warnings };
    },
    (change, { title }) =>
      touchesTitle(change, title) ||
      (change.kind === "event" &&
        (named(change.event).wants.includes(wantId) ||
          change.event.name.startsWith("warning_") ||
          change.event.name === "config_applied")),
  );
  const [scoping, setScoping] = useState(false);
  const [picking, setPicking] = useState(false);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  const { want, seasons, title: got, warnings } = loaded.value;
  const noTracker = want.not_searched === "no_tracker";
  const { title } = want;
  const parts = seasons.flatMap((group) => group.parts);
  const episodes = episodesOf(parts);
  const show = isShow(title.kind);
  const refresh = (said?: string) => {
    setNotice(said);
    announceChange();
  };
  const which = (ids: Part["id"][]) =>
    show ? episodesLabel(partNumbers(ids.flatMap((id) => parts.find((part) => part.id === id) ?? []))) : "";
  const missing = parts.filter((part) => part.state === "missing");
  const titlePath = `/titles/${title.id}`;

  return (
    <article>
      <header className="title-head">
        <Link to={titlePath} className="gate">
          <Poster url={title.poster} />
        </Link>
        <div>
          <h1>
            <Link to={titlePath}>{withoutYear(title.name, title.year)}</Link>
          </h1>
          <p className="meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
          </p>
          {notice && <p className="notice">{notice}</p>}
          <div className="actions">
            {want.ask_again && offers(want.state, "ask_again") && <AskAgain want={want} scope={want.ask_again} />}
            {want.matched && missing.length > 0 && offers(want.state, "search") && <SearchNow want={want} disabled={noTracker} onChanged={refresh} />}
            {want.matched && offers(want.state, "pick") && !picking && (
              <button type="button" disabled={noTracker} onClick={() => setPicking(true)}>
                {RELEASE_CHOICE_LABEL.pick}
              </button>
            )}
            {offers(want.state, "cancel") && <CancelWant want={want} downloads={got.downloads} onChanged={() => navigate("/wants")} />}
          </div>
          <TagEditor title={title} />
        </div>
        <Facts want={want} files={got.media_files.length} minutes={show ? undefined : spanMinutes(parts[0]?.running)}>
          {show && want.matched && (
            <>
              <dt>Episodes</dt>
              <dd className="lines">
                <span>
                  {scopeLabel(want.scope, title.kind)}
                  {episodes.length > 0 && !scoping && offers(want.state, "episodes") && (
                    <button type="button" className="link" onClick={() => setScoping(true)}>
                      Change episodes
                    </button>
                  )}
                </span>
                <span>{countsWords(want.progress)}</span>
              </dd>
            </>
          )}
          {want.matched && noTracker && missing.length > 0 && want.state !== "read_only" && (
            <>
              <dt>Missing</dt>
              <dd>
                {which(missing.map((part) => part.id)) && `${which(missing.map((part) => part.id))} · `}
                <Link to="/settings/trackers">No Tracker</Link>
              </dd>
            </>
          )}
          {want.matched && (
            <>
              <dt>Release</dt>
              <dd>{want.picked.length === 0 ? RELEASE_CHOICE_LABEL.best : show ? `Picked ${which(want.picked)}` : "Picked"}</dd>
            </>
          )}
          {/* With no Tracker, the row above says why; older misses would only confuse. */}
          {!noTracker && want.missed.length > 0 && (
            <>
              <dt>Missing</dt>
              <dd className="lines">
                {want.missed.map((missed) => (
                  <span key={missed.job_id}>
                    {which(missed.part_ids) && `${which(missed.part_ids)} · `}
                    {missed.words}
                    {missed.best && (
                      <>
                        {" · "}
                        <code className="release">{missed.best.release_name}</code>
                      </>
                    )}
                  </span>
                ))}
              </dd>
            </>
          )}
        </Facts>
      </header>

      {warnings.length > 0 && (
        <ul className="warnings">
          {warnings.map((warning) => (
            <WarningItem key={warning.id} warning={warning} compact />
          ))}
        </ul>
      )}

      {!want.matched && <MatchPicker want={want} onMatched={() => refresh()} />}

      {picking && (
        <PickPanel
          want={want}
          parts={parts}
          onDone={(said) => {
            setPicking(false);
            refresh(said);
          }}
          onClose={() => setPicking(false)}
        />
      )}

      {want.choosing.map((choosing) => (
        <ChoosingPanel key={choosing.job_id} choosing={choosing} profileId={want.title.profile_id} />
      ))}

      {got.downloads.length > 0 && (
        <section className="panel">
          <h2>Downloads</h2>
          <ul className="shared">
            {got.downloads.map((download) => (
              <li key={download.client_download_id}>
                {which(download.part_ids) && <b>{which(download.part_ids)}</b>}
                <RunningDownload titleId={title.id} jobs={got.jobs} download={download} />
              </li>
            ))}
          </ul>
        </section>
      )}

      <NeedsHelp parts={parts.filter((part) => part.state === "needs_help")} want={want} picked={want.picked} onChanged={refresh} />
      <Refused titleId={title.id} parts={parts} want={want} onChanged={refresh} />

      {scoping && (
        <section className="panel">
          <h2>Episodes</h2>
          <ScopeEditor
            want={want}
            episodes={episodes}
            onDone={() => {
              setScoping(false);
              refresh();
            }}
            onClose={() => setScoping(false)}
          />
        </section>
      )}
    </article>
  );
}

/** State, Media path, Profile and times, as a small grid. */
function Facts(props: { want: WantDetail; files: number; minutes?: number | null; children: ReactNode }) {
  const { want, files, minutes, children } = props;
  const now = useNow();
  const choosing = want.choosing[0];
  return (
    <dl className="facts">
      <dt>State</dt>
      <dd className="state-lines">
        <span>
          <WantPill state={want.state} />
        </span>
        <WantLine want={want} linked={false} />
      </dd>
      {children}
      {files > 0 && (
        <>
          <dt>Files</dt>
          <dd>
            <Link to={`/titles/${want.title.id}`}>{countOf(files, "file")}</Link>
          </dd>
        </>
      )}
      <dt>Media path</dt>
      <dd>
        <MediaPathValue title={want.title} />
      </dd>
      <dt>Profile</dt>
      <dd>
        <ProfileSetting
          current={want.title.profile_id}
          minutes={minutes}
          onChoose={(profile_id) => call<WantSetOutput>("want_set", { want_id: want.id, profile_id })}
        />
      </dd>
      <dt>Added</dt>
      <dd>{dateLabel(want.added_at)}</dd>
      {want.matched && (
        <>
          <dt>Last search</dt>
          <dd>{want.searched_at ? <Ago at={want.searched_at} /> : "never"}</dd>
        </>
      )}
      {want.match_at && (
        <>
          <dt>Matches</dt>
          <dd>{untilLabel(want.match_at, now)}</dd>
        </>
      )}
      {want.search_at && (
        <>
          <dt>Next search</dt>
          <dd>{untilLabel(want.search_at, now)}</dd>
        </>
      )}
      {choosing && (
        <>
          <dt>Chooses at</dt>
          <dd>{shortTimeLabel(choosing.choose_at, now)}</dd>
        </>
      )}
    </dl>
  );
}

function ChoosingPanel({ choosing, profileId }: { choosing: Choosing; profileId: string | null }) {
  return (
    <section className="panel">
      <h2>Choosing</h2>
      <ChoosingTable choosing={choosing} profileId={profileId} />
    </section>
  );
}

/** A Want added by name only: the same search as adding, to pick which one was meant. */
function MatchPicker({ want, onMatched }: { want: Want; onMatched: () => void }) {
  const { title } = want;
  const found = useLoad(
    `title_search:${want.id}`,
    () => call<TitleSearchOutput>("title_search", { kind: title.kind, name: title.name, year: title.year }),
    false,
  );
  const { error, run } = useAction();
  const pick = (picked: TitleMetadata) => run(() => call<WantMatchOutput>("want_match", { want_id: want.id, ...picked.ids }), onMatched);
  return (
    <section className="panel">
      <h2>Match</h2>
      {found.status === "loading" && <Loading />}
      {found.status === "failed" && <ErrorBox error={found.error} />}
      {found.status === "ready" &&
        (found.value.titles.length === 0 ? (
          <dl className="fields">
            <dt>Searched</dt>
            <dd>
              {nameAndYear(title.name, title.year)}
            </dd>
            <dt>Found</dt>
            <dd>{countOf(0, title.kind)}</dd>
          </dl>
        ) : (
          <Candidates found={found.value.titles} onPick={pick} ownTitleId={title.id} />
        ))}
      {error && <ErrorBox error={error} />}
    </section>
  );
}

/** The Scope picker on an existing Want, previewed by `want_rescope`'s plan before saving. */
function ScopeEditor(props: { want: Want; episodes: Episode[]; onDone: () => void; onClose: () => void }) {
  const { want, episodes, onDone, onClose } = props;
  const [scope, setScope] = useState<Scope>(want.scope);
  const [plan, setPlan] = useState<WantRescopeOutput>();
  const [error, setError] = useState<OperationError>();
  const [saving, setSaving] = useState(false);
  // want_rescope refuses an empty Scope (#1950).
  const none = scopeIsEmpty(scope);

  useEffect(() => {
    let current = true;
    setPlan(undefined);
    setError(undefined);
    if (none) return;
    const timer = setTimeout(() => {
      call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope, plan: true }).then(
        (planned) => {
          if (!current) return;
          setPlan(planned);
          setError(undefined);
        },
        (e: unknown) => current && setError(toOperationError(e)),
      );
    }, 150);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [want.id, scope, none]);

  const save = () => {
    setSaving(true);
    return call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope }).then(
      (done) => {
        if (done.fulfilled) navigate(`/titles/${want.title.id}`);
        else onDone();
        return titleNamed(want.title);
      },
      (e: unknown) => {
        setError(toOperationError(e));
        setSaving(false);
        return false as const;
      },
    );
  };

  return (
    <div className="scope-editor">
      <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
      {none ? (
        <ScopePreview wanted={[]} skipped={[]} />
      ) : (
        plan && <ScopePreview wanted={plan.unskipped.map((change) => change.part)} skipped={plan.skipped.map((change) => change.part)} existing />
      )}
      {error && <ErrorBox error={error} />}
      <SaveCancel className="actions" disabled={saving || none || !plan} onSave={save} onCancel={onClose} />
    </div>
  );
}

/** Why a search started nothing; Already running only when no other cause holds. */
function searchedNotice({ jobs, not_searched }: WantSearchOutput): string | undefined {
  if (not_searched) return WANT_STATE_LABEL[not_searched];
  return jobs.length === 0 ? "Already running" : undefined;
}

/** Starts a search for every missing film or episode of the Want. */
function SearchNow(props: { want: Want; disabled: boolean; onChanged: (notice?: string) => void }) {
  const { want, disabled, onChanged } = props;
  const { pending: busy, error, run } = useAction();
  const search = () =>
    run(
      () => call<WantSearchOutput>("want_search", { want_id: want.id }),
      (answer) => onChanged(searchedNotice(answer)),
    );
  return (
    <>
      <button type="button" disabled={busy || disabled} onClick={search}>
        Search now
      </button>
      {error && <ErrorBox error={error} />}
    </>
  );
}

/** Pick release on a Want: one season or episode of a show at a time, then the Release. */
function PickPanel(props: { want: Want; parts: Part[]; onDone: (notice?: string) => void; onClose: () => void }) {
  const { want, parts, onDone, onClose } = props;
  const show = isShow(want.title.kind);
  const wanted = parts.filter((part) => part.state !== "skipped" && part.season != null);
  const seasons = [...new Set(wanted.map((part) => part.season as number))].sort((a, b) => a - b);
  // Two or more episodes open on Whole season: the list marks the rest Not wanted.
  const ownEpisode = (at?: number) => {
    const own = wanted.filter((part) => part.season === at);
    const whole = parts.filter((part) => part.season === at);
    return own.length === 1 && whole.length > 1 ? (own[0].number ?? undefined) : undefined;
  };
  const [season, setSeason] = useState<number | undefined>(seasons[0]);
  const [episode, setEpisode] = useState<number | undefined>(ownEpisode(seasons[0]));
  const [picked, setPicked] = useState<string>();
  const { pending: busy, error, run } = useAction();
  const at: PickAt = show ? { season, episode } : {};
  const episodes = wanted.filter((part) => part.season === season && part.number != null);
  const list = useReleaseList({ title_id: want.title.id }, !show || season !== undefined ? at : undefined, true);
  const nothing = nothingWords(list);
  const take = () =>
    run(
      () => call<WantSearchOutput>("want_search", { want_id: want.id, release_name: picked }),
      () => onDone(),
    );
  return (
    <section className="panel">
      <h2>{RELEASE_CHOICE_LABEL.pick}</h2>
      {show && (
        <div className="pick-at">
          <label htmlFor="pick-season">Season</label>
          <select
            id="pick-season"
            value={season}
            onChange={(e) => {
              setSeason(Number(e.target.value));
              setEpisode(ownEpisode(Number(e.target.value)));
              setPicked(undefined);
            }}
          >
            {seasons.map((one) => (
              <option key={one} value={one}>
                {seasonLabel(one)}
              </option>
            ))}
          </select>
          <label htmlFor="pick-episode">Episode</label>
          <select
            id="pick-episode"
            value={episode ?? ""}
            onChange={(e) => {
              setEpisode(e.target.value === "" ? undefined : Number(e.target.value));
              setPicked(undefined);
            }}
          >
            <option value="">Whole season</option>
            {episodes.map((part) => (
              <option key={part.id} value={part.number ?? ""}>
                {episodeCode(part.season, part.number)}
              </option>
            ))}
          </select>
        </div>
      )}
      {list.loaded.status === "loading" && <Loading />}
      {list.loaded.status === "failed" && <ErrorBox error={list.loaded.error} />}
      {nothing && <p className="muted">{nothing}</p>}
      {list.loaded.status === "ready" && list.loaded.value && <ReleasePicker list={list.loaded.value} picked={picked} onPick={setPicked} />}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        {list.listed === "some" && (
          <TakeButton running={list.loaded.status === "ready" ? list.loaded.value?.running_release : null} picked={picked} busy={busy} onTake={take} />
        )}
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </section>
  );
}

/** Clears each Refusal asked, one or every one of a Part, then searches the Want. */
async function clearAndSearch(clears: RefusalClearInput[], want: Want): Promise<string | undefined> {
  for (const clear of clears) {
    await call<RefusalClearOutput>("refusal_clear", clear);
  }
  return searchedNotice(await call<WantSearchOutput>("want_search", { want_id: want.id }));
}

/**
 * Why each Part needs help: the last step of the newest Job that left it so. Parts with one cause share a line.
 * #2061: a stale cause after a recovery, and none for a Warning-only Part.
 */
function needsHelpCauses(parts: Part[], jobs: JobSummary[]): { partIds: Part["id"][]; cause: string }[] {
  const lines: { partIds: Part["id"][]; cause: string }[] = [];
  for (const part of parts) {
    const job = jobs.find((job) => job.needs_help && job.last_step && job.part_ids.includes(part.id));
    if (!job?.last_step) continue;
    const cause = endedReason(job.last_step);
    const line = lines.find((line) => line.cause === cause);
    if (line) line.partIds.push(part.id);
    else lines.push({ partIds: [part.id], cause });
  }
  return lines;
}

/** Each needing Part's cause, one line per cause. */
function NeedsHelpCauses({ parts, want }: { parts: Part[]; want: Want }) {
  // Last changed first: the first Job naming a Part is the one that left it needing help.
  const jobs = useLoad(
    `job_list:${want.id}:${parts.map((part) => part.id).join(",")}`,
    () => call<JobListOutput>("job_list", { want_id: want.id, limit: MAX_PAGE }),
    (change) => change.kind === "nudge" && change.nudge.name === "job",
  );
  if (jobs.status === "failed") return <ErrorBox error={jobs.error} />;
  const causes = jobs.status === "ready" ? needsHelpCauses(parts, jobs.value.items) : [];
  if (causes.length === 0) return null;
  const show = isShow(want.title.kind);
  return (
    <ul className="causes">
      {causes.map(({ partIds, cause }) => (
        <li key={partIds.join()}>
          {show && `${episodesLabel(partNumbers(parts.filter((part) => partIds.includes(part.id))))} · `}
          {cause}
        </li>
      ))}
    </ul>
  );
}

/** A Part needs help only for a cause a person fixes. Try again searches once it is, still skipping refused Releases. */
function NeedsHelp(props: { parts: Part[]; want: Want; picked: Part["id"][]; onChanged: (notice?: string) => void }) {
  const { parts, want, picked, onChanged } = props;
  // A failed pick waits for the person: trying again means Bowerbird chooses this time.
  const pickFailed = parts.length > 0 && parts.every((part) => picked.includes(part.id));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  if (parts.length === 0) return null;

  const tryAgain = async () => {
    setBusy(true);
    setError(undefined);
    try {
      onChanged(await clearAndSearch(parts.map((part) => ({ part_id: part.id, keep: true })), want));
    } catch (e: unknown) {
      setError(toOperationError(e));
      onChanged();
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel needs-help">
      <h2>Needs help</h2>
      <NeedsHelpCauses parts={parts} want={want} />
      <button type="button" className="primary" disabled={busy} onClick={() => void tryAgain()}>
        {pickFailed ? RELEASE_CHOICE_LABEL.best : "Try again"}
      </button>
      {error && <ErrorBox error={error} />}
    </section>
  );
}

/** The Releases refused for the Want's Parts, whatever state the Parts are in. Forget lets them be taken again. */
export function Refused(props: { titleId: string; parts: Part[]; want: Want; onChanged: (notice?: string) => void }) {
  const { titleId, parts, want, onChanged } = props;
  const [busy, setBusy] = useState(false);
  const confirm = useConfirm();
  const [error, setError] = useState<OperationError>();
  const ids = parts.map((part) => part.id).join(",");
  const loaded = useLoad(
    `refusal_list:${titleId}:${ids}`,
    () => (ids ? call<RefusalListOutput>("refusal_list", { title_id: titleId }) : Promise.resolve({ refusals: [], seeding: [] })),
    (change) =>
      (change.kind === "event" && ["release_refused", "refusal_cleared", "download_replaced"].includes(change.event.name)) ||
      (change.kind === "nudge" && change.nudge.name === "job"),
  );
  const refusals: Refusal[] = loaded.status === "ready" ? loaded.value.refusals : [];
  const seeding = loaded.status === "ready" ? loaded.value.seeding : [];
  const mine = refusals.filter((refusal) => parts.some((part) => part.id === refusal.part_id));
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (mine.length === 0) return null;
  const forgets = offers(want.state, "forget");
  const episodes = parts.some((part) => part.season != null);
  const label = (partId: Part["id"]) => {
    const part = parts.find((p) => p.id === partId);
    return part?.season != null ? episodeCode(part.season, part.number) : "";
  };

  const forget = async (one?: Refusal) => {
    setBusy(true);
    setError(undefined);
    const clears = one
      ? [{ part_id: one.part_id, refusal_id: one.id }]
      : [...new Set(mine.map((refusal) => refusal.part_id))].map((part_id) => ({ part_id }));
    try {
      onChanged(await clearAndSearch(clears, want));
    } catch (e: unknown) {
      setError(toOperationError(e));
      onChanged();
    } finally {
      setBusy(false);
      confirm.done();
    }
  };

  return (
    <section className="panel">
      <h2>Refused</h2>
      <table className="list failed stack">
        <thead>
          <tr>
            {episodes && <th>Episode</th>}
            <th>Release</th>
            <th>What happened</th>
            <th>When</th>
            {forgets && <th aria-label="Forget" />}
          </tr>
        </thead>
        <tbody>
          {mine.map((refusal) => (
            <tr key={refusal.id}>
              {episodes && <td data-label="Episode">{label(refusal.part_id)}</td>}
              <td data-label="Release">
                <code className="release">{refusal.release_name}</code>
                {refusal.client_download_id && seeding.includes(refusal.client_download_id) && (
                  <span className="pill">{DOWNLOAD_WORDS.seeding}</span>
                )}
              </td>
              <td data-label="What happened">{refusal.reason}</td>
              <td data-label="When" className="when">
                {timeLabel(refusal.refused_at)}
              </td>
              {forgets && (
                <td>
                  <button type="button" disabled={busy} onClick={() => void forget(refusal)}>
                    Forget
                  </button>
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {!forgets ? null : confirm.asking ? (
        <Confirm as="span" back="Back" busy={busy} onBack={confirm.back}>
          <button type="button" className="danger" disabled={busy} onClick={() => void forget()}>
            Forget {mine.length} and search
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
          Forget and search again…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </section>
  );
}
