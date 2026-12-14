import { type ReactNode, useEffect, useState } from "react";
import { call, type OperationError } from "../api";
import { ChoosingTable } from "../choosing";
import { Confirm, useConfirm } from "../confirm";
import {
  Ago,
  DownloadBar,
  ErrorBox,
  KindTag,
  Loading,
  NotFound,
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
  Part,
  Refusal,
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
  countOf,
  countsWords,
  dateLabel,
  episodeCode,
  episodesLabel,
  isShow,
  offeredKind,
  partNumbers,
  scopeLabel,
  shortTimeLabel,
  timeLabel,
} from "../words";
import { MediaPathValue, touchesTitle } from "./TitlePage";
import { WarningItem } from "./Warnings";

/**
 * A Want: what it is after, how far it got, and what can change. Gone once fulfilled or cancelled.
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
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  const { want, seasons, title: got, warnings } = loaded.value;
  const noIndexer = want.not_searched === "no_indexer";
  const { title } = want;
  const parts = seasons.flatMap((group) => group.parts);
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
  const missing = parts.filter((part) => part.state === "missing");
  const titlePath = `/titles/${title.id}`;

  return (
    <article>
      <header className="title-head">
        <Link to={titlePath} className="gate">
          <Poster name={title.name} url={title.poster} />
        </Link>
        <div>
          <h1>
            <Link to={titlePath}>{title.name}</Link>
          </h1>
          <p className="meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
          </p>
          {notice && <p className="notice">{notice}</p>}
          <div className="actions">
            {want.matched && missing.length > 0 && want.state !== "read_only" && <SearchNow want={want} disabled={noIndexer} onChanged={refresh} />}
            <WantActions want={want} onChanged={() => navigate("/wants")} />
          </div>
          {title.tags.length > 0 && <Tags tags={title.tags} />}
        </div>
        <Facts want={want} files={got.media_files.length} minutes={show ? undefined : parts[0]?.running_minutes}>
          {show && want.matched && (
            <>
              <dt>Episodes</dt>
              <dd className="lines">
                <span>
                  {scopeLabel(want.scope, title.kind)}
                  {episodes.length > 0 && !scoping && (
                    <button type="button" className="link" onClick={() => setScoping(true)}>
                      Change episodes
                    </button>
                  )}
                </span>
                <span>{countsWords(want.progress)}</span>
              </dd>
            </>
          )}
          {want.matched && noIndexer && missing.length > 0 && want.state !== "read_only" && (
            <>
              <dt>Missing</dt>
              <dd>
                {which(missing.map((part) => part.id)) && `${which(missing.map((part) => part.id))} · `}
                <Link to="/settings/indexers">No Indexer</Link>
              </dd>
            </>
          )}
          {/* With no Indexer, the row above says why; older misses would only confuse. */}
          {!noIndexer && want.missed.length > 0 && (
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

      {want.collecting.map((collecting) => (
        <Choosing key={collecting.job_id} collecting={collecting} profileId={want.title.profile_id} />
      ))}

      {got.downloads.length > 0 && (
        <section className="panel">
          <h2>Downloads</h2>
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

      <NeedsHelp parts={parts.filter((part) => part.state === "needs_help")} want={want} onChanged={refresh} />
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

/** Cancel, which asks once, in the page. */
function WantActions({ want, onChanged }: { want: Want; onChanged: (want: Want) => void }) {
  const confirm = useConfirm();
  const { pending: busy, error, run } = useAction();

  return (
    <span className="want-actions">
      {confirm.asking ? (
        <Confirm as="span" back="Keep want" busy={busy} onBack={confirm.back}>
          <button type="button" className="danger" disabled={busy} onClick={() =>
              run(
                () => call<Want>("want_cancel", { want_id: want.id }),
                (changed) => {
                  confirm.done();
                  onChanged(changed);
                },
              )
            }
          >
            Cancel want, keep files
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" disabled={busy} onClick={() => confirm.ask(true)}>
          Cancel want…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </span>
  );
}

/** State, Media path, Profile and times, as a small grid. */
function Facts(props: { want: WantDetail; files: number; minutes?: number | null; children: ReactNode }) {
  const { want, files, minutes, children } = props;
  const now = useNow();
  const choosing = want.collecting[0];
  return (
    <dl className="facts">
      <dt>State</dt>
      <dd>
        <WantPill state={want.state} />
        {want.state === "unreleased" && want.out_date && <span className="muted"> {dateLabel(want.out_date)}</span>}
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
          <dd>{Date.parse(want.match_at) <= now ? "now" : shortTimeLabel(want.match_at, now)}</dd>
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

function Choosing({ collecting, profileId }: { collecting: Collecting; profileId: string | null }) {
  return (
    <section className="panel">
      <h2>Choosing</h2>
      <ChoosingTable collecting={collecting} profileId={profileId} />
    </section>
  );
}

/** A Want added by name only: the same search as adding, to pick which one was meant. */
function MatchPicker({ want, onMatched }: { want: Want; onMatched: () => void }) {
  const { title } = want;
  const found = useLoad(
    `title_search:${want.id}`,
    () => call<TitleSearchOutput>("title_search", { kind: offeredKind(title.kind), name: title.name, year: title.year }),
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
              {title.name}
              {title.year != null && ` (${title.year})`}
            </dd>
            <dt>Found</dt>
            <dd>{countOf(0, isShow(title.kind) ? "show" : "film")}</dd>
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

  useEffect(() => {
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
  }, [want.id, scope]);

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
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </div>
  );
}

/** Starts a search for every missing film or episode of the Want. */
function SearchNow(props: { want: Want; disabled: boolean; onChanged: (notice?: string) => void }) {
  const { want, disabled, onChanged } = props;
  const { pending: busy, error, run } = useAction();
  const search = () =>
    run(
      () => call<WantSearchOutput>("want_search", { want_id: want.id }),
      // A refusal shows from the re-read Want's `not_searched`.
      ({ jobs, not_searched }) => onChanged(jobs.length === 0 && !not_searched ? "Already running" : undefined),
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

/** Clears the Parts' Refusals (keeping them when `keep`), then searches the Want. */
async function clearAndSearch(partIds: Part["id"][], keep: boolean, want: Want): Promise<string | undefined> {
  for (const part_id of partIds) {
    await call<RefusalClearOutput>("refusal_clear", { part_id, keep });
  }
  const { jobs, not_searched } = await call<WantSearchOutput>("want_search", { want_id: want.id });
  return jobs.length === 0 && !not_searched ? "Already running" : undefined;
}

/** A Part needs help only for a cause a person fixes. Try again searches once it is, still skipping refused Releases. */
function NeedsHelp(props: { parts: Part[]; want: Want; onChanged: (notice?: string) => void }) {
  const { parts, want, onChanged } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  if (parts.length === 0) return null;

  const tryAgain = async () => {
    setBusy(true);
    setError(undefined);
    try {
      onChanged(await clearAndSearch(parts.map((part) => part.id), true, want));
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
      <button type="button" className="primary" disabled={busy} onClick={() => void tryAgain()}>
        Try again
      </button>
      {error && <ErrorBox error={error} />}
    </section>
  );
}

/** The Releases refused for the Want's Parts, whatever state the Parts are in. Forget lets them be taken again. */
function Refused(props: { titleId: string; parts: Part[]; want: Want; onChanged: (notice?: string) => void }) {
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
  const episodes = parts.some((part) => part.season != null);
  const label = (partId: Part["id"]) => {
    const part = parts.find((p) => p.id === partId);
    return part?.season != null ? episodeCode(part.season, part.number) : "";
  };

  const forget = async () => {
    setBusy(true);
    setError(undefined);
    try {
      onChanged(await clearAndSearch([...new Set(mine.map((refusal) => refusal.part_id))], false, want));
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
            </tr>
          ))}
        </tbody>
      </table>
      {confirm.asking ? (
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
