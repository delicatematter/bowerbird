import { useEffect, useState } from "react";
import { call, type OperationError } from "../api";
import { WantActions } from "../actions";
import {
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  SearchTimes,
  StatePill,
  Tags,
  announceChange,
  toOperationError,
  useAction,
  useChoices,
  useLoad,
} from "../common";
import { named } from "../live";
import { Candidates } from "../pick";
import { Link, navigate } from "../router";
import { ScopePicker, ScopePreview, type Episode } from "../scope";
import type {
  Part,
  Refusal,
  RefusalClearOutput,
  RefusalListOutput,
  Scope,
  TitleGetOutput,
  TitleSearchOutput,
  Want,
  WantGetOutput,
  WantMatchOutput,
  WantRescopeOutput,
  WantSearchOutput,
  WarningListOutput,
  WouldTake,
} from "../types";
import {
  WANT_STATE_LABEL,
  dateLabel,
  episodeCode,
  episodesLabel,
  isShow,
  missedWords,
  partNumbers,
  profileWords,
  releasesWords,
  progressWords,
  scopeLabel,
  timeLabel,
  wantState,
} from "../words";
import { touchesTitle } from "./TitlePage";
import { WarningItem } from "./Warnings";

/**
 * A Want: what it is after, how far it got, and what can change. Gone once fulfilled or cancelled. It
 * stands alone while nothing is held, since the Title is not in the Library until a file is.
 */
export function WantPage({ wantId }: { wantId: string }) {
  // What the last search or clear did; the Part's new state alone is easy to miss.
  const [notice, setNotice] = useState<string>();
  const loaded = useLoad(
    `want:${wantId}`,
    async () => {
      const { want, shadow } = await call<WantGetOutput>("want_get", { want_id: wantId });
      const [title, { items: warnings }] = await Promise.all([
        call<TitleGetOutput>("title_get", { title_id: want.title.id }),
        call<WarningListOutput>("warning_list", { want_id: wantId }),
      ]);
      return { want, shadow, title, warnings };
    },
    (change, { title }) =>
      touchesTitle(change, title) ||
      (change.kind === "event" &&
        (named(change.event).wants.includes(wantId) || change.event.name.startsWith("warning_"))),
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") {
      return (
        <Empty title="Nothing is wanted here any more">
          It got everything it asked for, or was cancelled. The <Link to="/">library</Link> has what arrived.
        </Empty>
      );
    }
    return <ErrorBox error={loaded.error} />;
  }
  const { want, shadow, title: got, warnings } = loaded.value;
  const { title } = want;
  const parts = got.seasons.flatMap((group) => group.parts);
  const episodes: Episode[] = parts.flatMap((part) =>
    part.season != null && part.number != null ? [{ season: part.season, number: part.number }] : [],
  );
  const refresh = (said?: string) => {
    if (said !== undefined) setNotice(said);
    announceChange();
  };

  return (
    <article>
      <header className="title-head">
        <Poster name={title.name} url={title.poster} />
        <div>
          <p className="muted">Wanted</p>
          <h1>{title.name}</h1>
          <p className="card-meta">
            {title.year ?? "Year unknown"} · <KindTag kind={title.kind} /> · added {dateLabel(want.added_at)}
            {got.media_files.length > 0 && (
              <>
                {" · "}
                <Link to={`/titles/${title.id}`}>In the library</Link>
              </>
            )}
          </p>
          {title.tags.length > 0 && <Tags tags={title.tags} />}
          <p>
            <StatePill state={wantState(want)} label={WANT_STATE_LABEL[wantState(want)]} />{" "}
            {want.matched && progressWords(want.progress, title.kind)}
          </p>
          {want.missed.map((missed) => {
            const which = isShow(title.kind)
              ? episodesLabel(partNumbers(missed.part_ids.flatMap((id) => parts.find((part) => part.id === id) ?? [])))
              : "";
            return (
              <div key={missed.job_id}>
                <p>
                  {which && <b>{which}: </b>}
                  {missedWords(missed)}.
                </p>
              </div>
            );
          })}
          {want.collecting.map((collecting) => (
            <div key={collecting.job_id}>
              <b>Collecting: </b>
              {releasesWords(collecting.releases)} better than what is held so far; the best is{" "}
              <code>{collecting.best}</code>, at level {collecting.level}
              {collecting.on_target && ", on target"}. Bowerbird chooses at {timeLabel(collecting.choose_at)}.
              {collecting.collected.length > 0 && (
                <ul className="story-releases">
                  {collecting.collected.map((seen) => (
                    <li key={`${seen.name}@${seen.published_at}`}>
                      <code className="release">{seen.name}</code>
                      <span className="muted">
                        {" "}
                        · level {seen.level}
                        {seen.on_target && ", on target"} · out {timeLabel(seen.published_at)}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ))}
          {want.matched && (
            <p className="muted">
              <SearchTimes want={want} />
            </p>
          )}
          {notice && <p className="notice">{notice}</p>}
          <div className="actions">
            {want.matched && parts.some((part) => part.state === "missing") && (
              <SearchNow want={want} onChanged={refresh} />
            )}
            <WantActions want={want} onChanged={() => navigate("/wants")} />
          </div>
        </div>
      </header>

      {warnings.length > 0 && (
        <ul className="warnings">
          {warnings.map((warning) => (
            <WarningItem key={warning.id} warning={warning} compact />
          ))}
        </ul>
      )}

      {!want.matched && <MatchPicker want={want} onMatched={() => refresh()} />}

      {shadow && <ShadowRun want={want} parts={parts} />}

      {got.downloads.length > 0 && (
        <section className="panel">
          <h2>On its way</h2>
          <ul className="shared">
            {got.downloads.map((download) => {
              const which = episodesLabel(
                partNumbers(download.part_ids.flatMap((id) => parts.find((part) => part.id === id) ?? [])),
              );
              return (
                <li key={download.client_download_id}>
                  {which && <b>{which}</b>}
                  <DownloadBar download={download} />
                </li>
              );
            })}
          </ul>
        </section>
      )}

      <NeedsHelp
        titleId={title.id}
        parts={parts.filter((part) => part.state === "needs_help")}
        want={want}
        onChanged={refresh}
      />

      {isShow(title.kind) && (
        <section className="panel">
          <h2>What it is after</h2>
          <p>{scopeLabel(want.scope, title.kind)}</p>
          {episodes.length > 0 && <ScopeEditor want={want} episodes={episodes} onDone={refresh} />}
        </section>
      )}

      <section className="panel">
        <h2>Profile</h2>
        <ProfileChooser
          current={want.profile_id}
          note="It stays with the show or film once everything is in, and decides its upgrades."
          onChoose={(profile_id) => call<Want>("want_set", { want_id: want.id, profile_id })}
        />
      </section>
    </article>
  );
}

/** Stands for "never upgrade" among the Profile ids, which are config ids and cannot hold a space. */
const NEVER = "never upgrade";

/**
 * The Profiles to choose from, each with its levels in words; saves on change. With `onNever`, a
 * Title can also be set to never upgrade (`current` null then).
 */
export function ProfileChooser(props: {
  current: string | null;
  note: string;
  onChoose: (profileId: string) => Promise<unknown>;
  onNever?: () => Promise<unknown>;
}) {
  const { note, onChoose, onNever } = props;
  const current = props.current ?? (onNever ? NEVER : null);
  const choices = useChoices();
  const action = useAction();
  const [picked, setPicked] = useState<string>();
  // The pick shows at once; the server's value replaces it once it answers or refuses.
  useEffect(() => setPicked(undefined), [current, action.error]);
  if (choices.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  const shown = picked ?? current;
  const choose = (id: string) => {
    setPicked(id);
    action.run(() => (id === NEVER && onNever ? onNever() : onChoose(id)));
  };
  return (
    <>
      <div className="choices" role="radiogroup" aria-label="Profile">
        {choices.value.profiles.map((p) => (
          <label key={p.id} className={p.id === shown ? "choice on" : "choice"}>
            <input
              type="radio"
              name="profile"
              disabled={action.pending}
              checked={p.id === shown}
              onChange={() => choose(p.id)}
            />
            <span className="choice-name">{p.id}</span>
            <span className="choice-words">{profileWords(p)}</span>
          </label>
        ))}
        {onNever && (
          <label className={shown === NEVER ? "choice on" : "choice"}>
            <input
              type="radio"
              name="profile"
              disabled={action.pending}
              checked={shown === NEVER}
              onChange={() => choose(NEVER)}
            />
            <span className="choice-name">{NEVER}</span>
            <span className="choice-words">Keep the files as they are; nothing replaces them.</span>
          </label>
        )}
      </div>
      <p className="muted">
        {note} <Link to="/settings/profiles">What each Profile looks for</Link>
      </p>
      {action.error && <ErrorBox error={action.error} />}
    </>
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
  const [error, setError] = useState<OperationError>();
  const pick = (tmdb_id: number) => {
    setError(undefined);
    call<WantMatchOutput>("want_match", { want_id: want.id, tmdb_id })
      .then(onMatched)
      .catch((e: unknown) => setError(toOperationError(e)));
  };
  return (
    <section className="panel">
      <h2>Which one?</h2>
      <p className="muted">
        “{title.name}”{title.year != null && ` (${title.year})`} is not matched yet. Pick the one you mean.
      </p>
      {found.status === "loading" && <Loading />}
      {found.status === "failed" && <ErrorBox error={found.error} />}
      {found.status === "ready" &&
        (found.value.titles.length === 0 ? (
          <p className="muted">The metadata source finds nothing by this name. Bowerbird keeps trying.</p>
        ) : (
          <Candidates found={found.value.titles} onPick={(t) => t.ids.tmdb_id != null && pick(t.ids.tmdb_id)} />
        ))}
      {error && <ErrorBox error={error} />}
    </section>
  );
}

/** The Scope picker on an existing Want, previewed by `want_rescope`'s plan before saving. */
function ScopeEditor(props: { want: Want; episodes: Episode[]; onDone: () => void }) {
  const { want, episodes, onDone } = props;
  const [open, setOpen] = useState(false);
  const [scope, setScope] = useState<Scope>(want.scope);
  const [plan, setPlan] = useState<WantRescopeOutput>();
  const [error, setError] = useState<OperationError>();
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    let current = true;
    setPlan(undefined);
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
  }, [open, want.id, scope]);

  if (!open) {
    return (
      <button type="button" onClick={() => setOpen(true)}>
        Change episodes
      </button>
    );
  }

  const save = () => {
    setSaving(true);
    call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope })
      .then((done) => (done.fulfilled ? navigate(`/titles/${want.title.id}`) : onDone()))
      .catch((e: unknown) => {
        setError(toOperationError(e));
        setSaving(false);
      });
  };

  return (
    <div className="scope-editor">
      <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
      {plan && <ScopePreview wanted={plan.unskipped.length} skipped={plan.skipped.length} existing />}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        <button type="button" className="primary" disabled={saving || !plan} onClick={save}>
          Save
        </button>
        <button type="button" onClick={() => setOpen(false)}>
          Close
        </button>
      </div>
    </div>
  );
}

/**
 * Shadow mode on: whether this Want runs for real, what its shadowed Jobs would take, and
 * the switch between the two.
 */
function ShadowRun({ want, parts }: { want: Want; parts: Part[] }) {
  const action = useAction();
  const setLive = (live: boolean) => action.run(() => call<Want>("want_live", { want_id: want.id, live }));
  return (
    <section className="panel">
      <h2>{want.live ? "Live" : "Shadow run"}</h2>
      <p className="muted">
        {want.live
          ? "Shadow mode is on, but this one is grabbed, downloaded, unpacked, checked and placed for real. Once everything is in, its upgrades are shadowed again."
          : "Shadow mode is on: Bowerbird decides what it would take and grabs nothing."}
      </p>
      {!want.live &&
        (want.would_take.length === 0 ? (
          <p className="muted">Nothing chosen yet.</p>
        ) : (
          <ul className="refusals">
            {want.would_take.map((chosen) => (
              <WouldTakeItem key={chosen.job_id} chosen={chosen} parts={parts} />
            ))}
          </ul>
        ))}
      {action.error && <ErrorBox error={action.error} />}
      <div className="actions">
        <button
          type="button"
          className={want.live ? undefined : "primary"}
          disabled={action.pending}
          onClick={() => setLive(!want.live)}
        >
          {want.live ? "Back to shadow" : "Go live"}
        </button>
      </div>
    </section>
  );
}

function WouldTakeItem({ chosen, parts }: { chosen: WouldTake; parts: Part[] }) {
  const which = episodesLabel(partNumbers(chosen.part_ids.flatMap((id) => parts.find((part) => part.id === id) ?? [])));
  return (
    <li>
      <code>{chosen.release_name}</code>
      <span>
        {which && <b>{which} · </b>}
        {chosen.level}
      </span>
      <span className="muted">{timeLabel(chosen.decided_at)}</span>
    </li>
  );
}

/** Starts a search for every missing film or episode of the Want. */
function SearchNow({ want, onChanged }: { want: Want; onChanged: (notice: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const search = () => {
    setBusy(true);
    setError(undefined);
    call<WantSearchOutput>("want_search", { want_id: want.id })
      .then(({ jobs }) => onChanged(searchedWords(jobs.length)))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <>
      <button type="button" disabled={busy} onClick={search}>
        {busy ? "Searching…" : "Search now"}
      </button>
      {error && <ErrorBox error={error} />}
    </>
  );
}

function searchedWords(jobs: number): string {
  return jobs === 0
    ? "Nothing to search: it is already being worked on."
    : `Searching now${jobs > 1 ? ` (${jobs} searches)` : ""}. Activity follows it.`;
}

/** Refusals given for the same reason, said once; newest first, as they come. */
function byReason(refusals: Refusal[]): { reason: string; refusals: Refusal[] }[] {
  const groups = new Map<string, Refusal[]>();
  for (const refusal of refusals) groups.set(refusal.reason, [...(groups.get(refusal.reason) ?? []), refusal]);
  return [...groups].map(([reason, same]) => ({ reason, refusals: same }));
}

/**
 * Why each Part that needs help does: the Releases given up on, newest first. Clearing
 * forgets them, so Decide may pick them again, and searches at once.
 */
function NeedsHelp(props: { titleId: string; parts: Part[]; want: Want; onChanged: (notice: string) => void }) {
  const { titleId, parts, want, onChanged } = props;
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const ids = parts.map((part) => part.id).join(",");
  const loaded = useLoad(
    `refusal_list:${titleId}:${ids}`,
    () => (ids ? call<RefusalListOutput>("refusal_list", { title_id: titleId }) : Promise.resolve({ refusals: [], untried: [] })),
    (change) => change.kind === "event" && ["release_refused", "refusal_cleared"].includes(change.event.name),
  );
  if (parts.length === 0) return null;
  const refusals = loaded.status === "ready" ? loaded.value.refusals : [];
  const film = parts.length === 1 && parts[0]?.season == null;
  // Acceptable releases never tried: clearing a Part with some keeps its given-up ones skipped,
  // so these are. Per Part: one with none left must forget its given-up ones, or it searches,
  // finds nothing and is stuck with no panel to clear it.
  const left = (loaded.status === "ready" ? loaded.value.untried : []).filter(
    (one) => one.release_names.length > 0 && parts.some((part) => part.id === one.part_id),
  );
  const untried = left.flatMap((one) => one.release_names);
  const keeps = (partId: (typeof parts)[number]["id"]) => left.some((one) => one.part_id === partId);
  const keep = left.length > 0;
  const keepAll = parts.every((part) => keeps(part.id));

  const clear = async () => {
    setBusy(true);
    setError(undefined);
    let cleared = 0;
    let done = 0;
    const forgot = () =>
      [
        keepAll ? "" : `Forgot ${cleared} ${cleared === 1 ? "release" : "releases"}.`,
        keepAll ? "Kept skipping the releases given up on." : keep ? "Kept skipping them where others were left to try." : "",
      ]
        .filter(Boolean)
        .join(" ");
    try {
      for (const part of parts) {
        cleared += (await call<RefusalClearOutput>("refusal_clear", { part_id: part.id, keep: keeps(part.id) })).cleared;
        done += 1;
      }
      const { jobs } = await call<WantSearchOutput>("want_search", { want_id: want.id });
      onChanged(`${forgot()} ${searchedWords(jobs.length)}`);
      setConfirming(false);
    } catch (e: unknown) {
      const failed = toOperationError(e);
      setError(failed);
      // Some Parts are already cleared: reread, and say so in the notice, since this panel
      // and its error go away once no Part needs help.
      if (done > 0) onChanged(`${forgot()} Then it failed: ${failed.message}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel needs-help">
      <h2>{film ? "Why it needs help" : `${parts.length} ${parts.length === 1 ? "episode needs" : "episodes need"} help`}</h2>
      <p className="muted">
        Bowerbird gave up on each release below and stopped searching
        {keep &&
          `; ${untried.length} more acceptable ${
            untried.length === 1 ? "release was" : "releases were"
          } on offer and not tried: ${untried.join(", ")}`}
        .
      </p>
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {parts.map((part) => {
        const mine = refusals.filter((refusal) => refusal.part_id === part.id);
        return (
          <div key={part.id}>
            {!film && (
              <h3>
                {episodeCode(part.season, part.number)} {part.name}
              </h3>
            )}
            {loaded.status === "ready" && mine.length === 0 ? (
              <p className="muted">No release was given up on; a later step failed. Activity has the details.</p>
            ) : (
              <ul className="refusals">
                {byReason(mine).map(({ reason, refusals: same }) => (
                  <li key={reason}>
                    {same.length === 1 && same[0] ? (
                      <>
                        <code>{same[0].release_name}</code>
                        <span>{reason}</span>
                      </>
                    ) : (
                      <details>
                        <summary>
                          {releasesWords(same.length)}: {reason}
                        </summary>
                        <ul>
                          {same.map((refusal) => (
                            <li key={refusal.id}>
                              <code className="release">{refusal.release_name}</code>
                            </li>
                          ))}
                        </ul>
                      </details>
                    )}
                    <span className="muted">{same[0] && timeLabel(same[0].refused_at)}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        );
      })}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        {confirming ? (
          <span className="confirm" role="alert">
            {!keep
              ? "Forget these releases and search again? Any of them may be chosen again."
              : `Search again, trying the ${untried.length === 1 ? "release" : `${untried.length} releases`} not tried yet? ${
                  keepAll
                    ? "The ones given up on stay skipped."
                    : "Episodes with releases left to try keep the given-up ones skipped; the rest forget theirs, and any of those may be chosen again."
                }`}{" "}
            <button type="button" className="primary" disabled={busy} onClick={() => void clear()}>
              Clear and search again
            </button>{" "}
            <button type="button" disabled={busy} onClick={() => setConfirming(false)}>
              Keep them
            </button>
          </span>
        ) : (
          <button type="button" className="primary" onClick={() => setConfirming(true)}>
            Clear and search again…
          </button>
        )}
      </div>
    </section>
  );
}
