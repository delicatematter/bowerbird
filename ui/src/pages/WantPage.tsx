import { useEffect, useState } from "react";
import { MAX_PAGE, call, type OperationError } from "../api";
import { ChoosingTable } from "../choosing";
import { WantActions } from "../actions";
import {
  Ago,
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  Tags,
  WantPill,
  announceChange,
  toOperationError,
  useAction,
  useLoad,
} from "../common";
import { named, useNow } from "../live";
import { Candidates } from "../pick";
import { ProfileSetting } from "../profile-select";
import { Link, navigate } from "../router";
import { ScopePicker, ScopePreview, type Episode } from "../scope";
import type {
  Collecting,
  EventListOutput,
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
  countOf,
  countsWords,
  dateLabel,
  episodeCode,
  episodesLabel,
  isShow,
  missedWords,
  partNumbers,
  scopeLabel,
  shortTimeLabel,
  timeLabel,
} from "../words";
import { touchesTitle } from "./TitlePage";
import { WarningItem } from "./Warnings";

/**
 * A Want: what it is after, how far it got, and what can change. Gone once fulfilled or cancelled. It
 * stands alone while nothing is held, since the Title is not in the Library until a file is.
 */
export function WantPage({ wantId }: { wantId: string }) {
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
    if (loaded.error.kind === "not_found") return <WantEnded wantId={wantId} />;
    return <ErrorBox error={loaded.error} />;
  }
  const { want, shadow, title: got, warnings } = loaded.value;
  const { title } = want;
  const parts = got.seasons.flatMap((group) => group.parts);
  const episodes: Episode[] = parts.flatMap((part) =>
    part.season != null && part.number != null ? [{ season: part.season, number: part.number }] : [],
  );
  const show = isShow(title.kind);
  const refresh = (said?: string) => {
    setNotice(said);
    announceChange();
  };
  const which = (ids: Part["id"][]) =>
    show ? episodesLabel(partNumbers(ids.flatMap((id) => parts.find((part) => part.id === id) ?? []))) : "";

  return (
    <article>
      <header className="title-head">
        <Poster name={title.name} url={title.poster} />
        <div>
          <h1>{title.name}</h1>
          <p className="card-meta">
            {title.year ?? "Year unknown"} · <KindTag kind={title.kind} />
          </p>
          {title.tags.length > 0 && <Tags tags={title.tags} />}
          <Facts want={want} files={got.media_files.length} />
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

      {want.missed.length > 0 && (
        <section className="panel">
          <h2>Missing</h2>
          <dl className="facts">
            {want.missed.map((missed) => (
              <div key={missed.job_id} className="fact-group">
                {which(missed.part_ids) && (
                  <>
                    <dt>Episodes</dt>
                    <dd>{which(missed.part_ids)}</dd>
                  </>
                )}
                <dt>Reason</dt>
                <dd>{missedWords(missed)}</dd>
                {missed.best && (
                  <>
                    <dt>Closest</dt>
                    <dd>
                      <code className="release">{missed.best.release_name}</code>
                    </dd>
                  </>
                )}
              </div>
            ))}
          </dl>
        </section>
      )}

      {want.collecting.map((collecting) => (
        <Choosing key={collecting.job_id} collecting={collecting} profileId={want.profile_id} />
      ))}

      {got.downloads.length > 0 && (
        <section className="panel">
          <h2>{got.downloads.every((download) => download.state === "queued") ? WANT_STATE_LABEL.queued : WANT_STATE_LABEL.downloading}</h2>
          <ul className="shared">
            {got.downloads.map((download) => (
              <li key={download.client_download_id}>
                {which(download.part_ids) && <b>{which(download.part_ids)}</b>}
                <DownloadBar download={download} />
              </li>
            ))}
          </ul>
        </section>
      )}

      <NeedsHelp titleId={title.id} parts={parts.filter((part) => part.state === "needs_help")} want={want} onChanged={refresh} />

      {show && (
        <section className="panel">
          <h2>Episodes</h2>
          <p>{scopeLabel(want.scope, title.kind)}</p>
          {episodes.length > 0 && <ScopeEditor want={want} episodes={episodes} onDone={refresh} />}
        </section>
      )}
    </article>
  );
}

/** State, Profile and times, as a small grid. */
function Facts({ want, files }: { want: Want; files: number }) {
  const now = useNow();
  const choosing = want.collecting[0];
  return (
    <dl className="facts">
      <dt>State</dt>
      <dd>
        <WantPill state={want.state} />
      </dd>
      {isShow(want.title.kind) && want.matched && (
        <>
          <dt>Episodes</dt>
          <dd>{countsWords(want.progress)}</dd>
        </>
      )}
      {files > 0 && (
        <>
          <dt>Files</dt>
          <dd>
            <Link to={`/titles/${want.title.id}`}>{countOf(files, "file")}</Link>
          </dd>
        </>
      )}
      <dt>Profile</dt>
      <dd>
        <ProfileSetting
          current={want.profile_id}
          onChoose={(profile_id) => call<Want>("want_set", { want_id: want.id, profile_id })}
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
      {choosing ? (
        <>
          <dt>Chooses at</dt>
          <dd>{shortTimeLabel(choosing.choose_at, now)}</dd>
        </>
      ) : (
        want.comb_due_at && (
          <>
            <dt>Next search</dt>
            <dd>{new Date(want.comb_due_at).getTime() <= now ? "now" : shortTimeLabel(want.comb_due_at, now)}</dd>
          </>
        )
      )}
    </dl>
  );
}

function Choosing({ collecting, profileId }: { collecting: Collecting; profileId: string }) {
  return (
    <section className="panel">
      <h2>Choosing</h2>
      <ChoosingTable collecting={collecting} profileId={profileId} />
    </section>
  );
}

/**
 * A Want gone from its address: fulfilled or cancelled, read from its Event, and its Title.
 * Older than the last 500 of either, it reads as gone.
 */
function WantEnded({ wantId }: { wantId: string }) {
  const ended = useLoad(
    `want_ended:${wantId}`,
    async () => {
      for (const name of ["want_fulfilled", "want_cancelled"] as const) {
        const { items } = await call<EventListOutput>("event_list", { name, limit: MAX_PAGE });
        for (const event of items) {
          if ((event.name === "want_fulfilled" || event.name === "want_cancelled") && event.want.id === wantId) {
            return { fulfilled: event.name === "want_fulfilled", title: event.want.title };
          }
        }
      }
      return null;
    },
    false,
  );
  if (ended.status === "loading") return <Loading />;
  if (ended.status === "failed") return <ErrorBox error={ended.error} />;
  if (!ended.value) {
    return (
      <Empty title="Not found">
        <Link to="/wants">Wants</Link>
      </Empty>
    );
  }
  const { fulfilled, title } = ended.value;
  return (
    <Empty title={fulfilled ? WANT_STATE_LABEL.available : "Cancelled"}>
      <Link to={`/titles/${title.id}`}>
        {title.name}
        {title.year != null && ` (${title.year})`}
      </Link>
    </Empty>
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
      <h2>Match</h2>
      {found.status === "loading" && <Loading />}
      {found.status === "failed" && <ErrorBox error={found.error} />}
      {found.status === "ready" &&
        (found.value.titles.length === 0 ? (
          <dl className="fields">
            <dt>Searched</dt>
            <dd>
              {title.name}
              {title.year != null && ` (${title.year})`}
            </dd>
            <dt>Found</dt>
            <dd>{countOf(0, isShow(title.kind) ? "show" : "film")}</dd>
          </dl>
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

/** Shadow mode on: what this Want's shadowed Jobs would take, and the switch to live. */
function ShadowRun({ want, parts }: { want: Want; parts: Part[] }) {
  const action = useAction();
  const setLive = (live: boolean) => action.run(() => call<Want>("want_live", { want_id: want.id, live }));
  return (
    <section className="panel">
      <h2>{want.live ? "Live" : "Shadow run"}</h2>
      {!want.live && want.would_take.length > 0 && (
        <ul className="refusals">
          {want.would_take.map((chosen) => (
            <WouldTakeItem key={chosen.job_id} chosen={chosen} parts={parts} />
          ))}
        </ul>
      )}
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
function SearchNow({ want, onChanged }: { want: Want; onChanged: (notice?: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const search = () => {
    setBusy(true);
    setError(undefined);
    call<WantSearchOutput>("want_search", { want_id: want.id })
      .then(({ jobs }) => onChanged(jobs.length === 0 ? "Already running" : undefined))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <>
      <button type="button" disabled={busy} onClick={search}>
        Search now
      </button>
      {error && <ErrorBox error={error} />}
    </>
  );
}

/**
 * What failed for each Part that needs help, newest first, and what is left. Try next keeps
 * the given-up Releases skipped and searches, so only the untried are taken; a Part with
 * none left forgets its given-up ones instead, or it would search, find nothing and stay.
 */
function NeedsHelp(props: { titleId: string; parts: Part[]; want: Want; onChanged: (notice?: string) => void }) {
  const { titleId, parts, want, onChanged } = props;
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<OperationError>();
  const ids = parts.map((part) => part.id).join(",");
  const loaded = useLoad(
    `refusal_list:${titleId}:${ids}`,
    () => (ids ? call<RefusalListOutput>("refusal_list", { title_id: titleId }) : Promise.resolve({ refusals: [], untried: [] })),
    (change) => change.kind === "event" && ["release_refused", "refusal_cleared"].includes(change.event.name),
  );
  if (parts.length === 0) return null;
  const refusals: Refusal[] = loaded.status === "ready" ? loaded.value.refusals : [];
  const left = (loaded.status === "ready" ? loaded.value.untried : []).filter(
    (one) => one.release_names.length > 0 && parts.some((part) => part.id === one.part_id),
  );
  const untried = left.reduce((sum, one) => sum + one.release_names.length, 0);
  const keeps = (partId: Part["id"]) => left.some((one) => one.part_id === partId);
  const mine = refusals.filter((refusal) => parts.some((part) => part.id === refusal.part_id));
  const label = (partId: Part["id"]) => {
    const part = parts.find((p) => p.id === partId);
    return part?.season != null ? episodeCode(part.season, part.number) : "";
  };

  const tryNext = async () => {
    setBusy(true);
    setError(undefined);
    try {
      for (const part of parts) {
        await call<RefusalClearOutput>("refusal_clear", { part_id: part.id, keep: keeps(part.id) });
      }
      const { jobs } = await call<WantSearchOutput>("want_search", { want_id: want.id });
      onChanged(jobs.length === 0 ? "Already running" : undefined);
    } catch (e: unknown) {
      setError(toOperationError(e));
      onChanged();
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  return (
    <section className="panel needs-help">
      <h2>Needs help</h2>
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      <table className="list failed stack">
        <thead>
          <tr>
            {parts.some((part) => part.season != null) && <th>Episode</th>}
            <th>Release</th>
            <th>What happened</th>
            <th>When</th>
          </tr>
        </thead>
        <tbody>
          {mine.map((refusal) => (
            <tr key={refusal.id}>
              {parts.some((part) => part.season != null) && <td data-label="Episode">{label(refusal.part_id)}</td>}
              <td data-label="Release">
                <code className="release">{refusal.release_name}</code>
              </td>
              <td data-label="What happened">{refusal.reason}</td>
              <td data-label="When" className="when">
                {timeLabel(refusal.refused_at)}
              </td>
            </tr>
          ))}
          <tr className="left">
            {parts.some((part) => part.season != null) && <td />}
            <td colSpan={2}>{untried > 0 ? `${countOf(untried, "release")} not tried` : "None left to try"}</td>
            <td>
              {untried === 0 && !confirming ? (
                <button type="button" disabled={loaded.status !== "ready"} onClick={() => setConfirming(true)}>
                  Forget and search again…
                </button>
              ) : (
                <button type="button" className="primary" disabled={busy || loaded.status !== "ready"} onClick={() => void tryNext()}>
                  {untried > 0 ? "Try next" : `Forget ${mine.length} and search`}
                </button>
              )}
            </td>
          </tr>
        </tbody>
      </table>
      {error && <ErrorBox error={error} />}
    </section>
  );
}
