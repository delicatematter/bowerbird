import { type ReactNode, useEffect, useRef, useState } from "react";
import { call, type OperationError } from "../api";
import { RunningDownload } from "../cancel-download";
import { ChoosingTable } from "../choosing";
import { FileCompared } from "../comparison";
import { Confirm, useConfirm } from "../confirm";
import {
  When,
  ErrorBox,
  Loading,
  NotFound,
  WantLine,
  WantPill,
  announceChange,
  toOperationError,
  useAction,
  useLoad,
  ReleaseName,
} from "../common";
import { named, touchesTitle } from "../live";
import { Candidates } from "../pick";
import { useFocusBack } from "../panel";
import { ProfileSetting } from "../profile-select";
import { TitlePick } from "../title-pick";
import { Link, navigate, redirect, useLocation } from "../router";
import { say, titleNamed } from "../notice";
import { SaveCancel } from "../save-cancel";
import { ScopePicker, ScopePreview, episodesOf, type Episode } from "../scope";
import { scopeIsEmpty } from "../scope-adding";
import type {
  Choosing,
  NeedsHelp as NeedsHelpLine,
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
  countOf,
  countsWords,
  dotJoined,
  episodesLabel,
  isShow,
  nameAndYear,
  outOf,
  partNumbers,
  scopeLabel,
  spanMinutes,
  WARNING_KIND_LABEL,
} from "../words";
import { offers } from "../want-actions";
import { HeadActions, MediaPathValue, MoveTo, Rematch, SearchFacts, TitleHead, searchedNotice, type HeadPanel } from "../title-head";
import { WarningItem } from "./Warnings";

/**
 * A Want: what it is after, how far it got, and what can change.
 */
export function WantPage({ wantId }: { wantId: string }) {
  const loaded = useLoad(
    `want:${wantId}`,
    async () => {
      // Every Part: changing the Scope offers the skipped ones too.
      const { want, seasons, needs_help: needsHelp } = await call<WantGetOutput>("want_get", { want_id: wantId, skipped: true });
      const [title, { items: warnings }] = await Promise.all([
        call<TitleGetOutput>("title_get", { title_id: want.title.id, held_or_wanted: true }),
        call<WarningListOutput>("warning_list", { want_id: wantId }),
      ]);
      return { want, seasons, needsHelp, title, warnings };
    },
    (change, { title }) =>
      touchesTitle(change, title) ||
      (change.kind === "event" &&
        (named(change.event).wants.includes(wantId) ||
          change.event.name.startsWith("warning_") ||
          change.event.name === "config_applied")),
  );
  const [scoping, setScoping] = useState(false);
  const [panel, setPanel] = useState<HeadPanel>();
  // `?pick=1`: a cancel's Select different Release, from this page or another.
  const { path, query } = useLocation();
  const askedToPick = query.has("pick");
  useEffect(() => {
    if (!askedToPick) return;
    setPanel({ pick: {} });
    redirect(path);
  }, [askedToPick, path]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound back={{ to: "/wants", label: "Wants" }} />;
    return <ErrorBox error={loaded.error} />;
  }
  const { want, seasons, needsHelp, title: got, warnings } = loaded.value;
  const { title } = want;
  const parts = seasons.flatMap((group) => group.parts);
  const episodes = episodesOf(parts);
  const show = isShow(title.kind);
  const minutes = show ? undefined : spanMinutes(parts[0]?.running);
  const refresh = (said?: string) => {
    if (said) say({ word: said, ...titleNamed(title) });
    announceChange();
  };
  const which = (ids: Part["id"][]) =>
    show ? episodesLabel(partNumbers(ids.flatMap((id) => parts.find((part) => part.id === id) ?? []))) : "";

  return (
    <article>
      <TitleHead
        title={title}
        page="Want"
        minutes={minutes}
        posterTo={`/titles/${title.id}`}
        actions={
          <HeadActions
            title={title}
            want={want}
            parts={parts}
            downloads={got.downloads}
            panel={panel}
            onPanel={setPanel}
            onCanceled={() => navigate("/wants")}
          />
        }
        facts={
          <Facts want={want} parts={parts} files={got.media_files.length} minutes={minutes}>
            {show && want.matched && (
              <>
                <dt>Episodes</dt>
                <dd className="lines">
                  <span>
                    {scopeLabel(want.scope, title.kind)}
                    {episodes.length > 0 && offers(want.state, "episodes") && (
                      <button type="button" className="link" aria-pressed={scoping} onClick={() => setScoping(!scoping)}>
                        Change episodes
                      </button>
                    )}
                  </span>
                  <span>{countsWords({ ...want.progress, parts: outOf(want.progress) })}</span>
                </dd>
              </>
            )}
            {want.matched && (
              <>
                <dt>Release</dt>
                <dd>{want.picked.length === 0 ? RELEASE_CHOICE_LABEL.best : show ? `Picked ${which(want.picked)}` : "Picked"}</dd>
              </>
            )}
          </Facts>
        }
      />

      {warnings.length > 0 && (
        <ul className="warnings">
          {warnings.map((warning) => (
            <WarningItem key={warning.id} warning={warning} compact />
          ))}
        </ul>
      )}

      {!want.matched && <MatchPicker want={want} onMatched={() => refresh()} />}

      {scoping && (
        <ScopeEditor
          want={want}
          episodes={episodes}
          onDone={() => {
            setScoping(false);
            refresh();
          }}
          onClose={() => setScoping(false)}
        />
      )}

      {panel && "rematch" in panel && <Rematch title={title} files={got.media_files} onDone={() => setPanel(undefined)} />}
      {panel && "move" in panel && <MoveTo title={title} onDone={() => setPanel(undefined)} />}
      {panel && "pick" in panel && (
        <TitlePick key={JSON.stringify(panel.pick)} title={title} parts={parts} at={panel.pick} onClose={() => setPanel(undefined)} />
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

      <NeedsHelp parts={parts} needsHelp={needsHelp} want={want} picked={want.picked} onChanged={refresh} />
      <Refused titleId={title.id} parts={parts} want={want} onChanged={refresh} />
    </article>
  );
}

/** State, Media path, Profile and times, as a small grid. */
function Facts(props: { want: WantDetail; parts: Part[]; files: number; minutes?: number | null; children: ReactNode }) {
  const { want, parts, files, minutes, children } = props;
  const choosing = want.choosing[0];
  return (
    <dl className="facts">
      <dt>State</dt>
      <dd className="state-lines">
        <span>
          <WantPill state={want.state} kind={want.title.kind} />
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
          title={want.title}
          current={want.title.profile_id}
          minutes={minutes}
          onChoose={(profile_id) => call<WantSetOutput>("want_set", { want_id: want.id, profile_id })}
        />
      </dd>
      <dt>Added</dt>
      <dd><When at={want.added_at} /></dd>
      <SearchFacts want={want} parts={parts} />
      {choosing && (
        <>
          <dt>Chooses</dt>
          <dd><When at={choosing.choose_at} due /></dd>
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
  const panel = useFocusBack<HTMLElement>();
  useEffect(() => panel.current?.querySelector<HTMLElement>("input, button")?.focus({ preventScroll: true }), []);
  // Scrolled again once the first plan is in: its preview makes the panel taller.
  const settled = useRef(false);
  useEffect(() => {
    if (settled.current) return;
    panel.current?.scrollIntoView({ block: "nearest" });
    settled.current = plan !== undefined;
  }, [panel, plan]);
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
    <section ref={panel} className="panel">
      <h2>Episodes</h2>
      <ScopePicker episodes={episodes} scope={scope} onChange={setScope} status={want.title.status} />
      {none ? (
        <ScopePreview wanted={[]} skipped={[]} />
      ) : (
        plan && (
          <ScopePreview
            wanted={plan.unskipped.map((change) => change.part)}
            skipped={plan.skipped.map((change) => change.part)}
            existing={{
              changed: plan.change !== null,
              future: plan.want.scope.future,
              wasFuture: want.scope.future,
              scope: scopeLabel(plan.want.scope, want.title.kind),
            }}
          />
        )
      )}
      {error && <ErrorBox error={error} />}
      <SaveCancel className="actions" disabled={saving || none || !plan} onSave={save} onCancel={onClose} />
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

/** Each cause `want_get` names, one line each. */
function NeedsHelpCauses({ needsHelp, parts, show }: { needsHelp: NeedsHelpLine[]; parts: Part[]; show: boolean }) {
  if (needsHelp.length === 0) return null;
  return (
    <ul className="causes">
      {needsHelp.map(({ part_ids, cause }) => (
        <li key={part_ids.join(",")}>
          {dotJoined([
            show && episodesLabel(partNumbers(parts.filter((part) => part_ids.includes(part.id)))),
            cause.from === "job" ? cause.reason : WARNING_KIND_LABEL.file_gone,
          ])}
        </li>
      ))}
    </ul>
  );
}

/** A Part needs help only for a cause a person fixes. Try again searches once it is, still skipping refused Releases. */
function NeedsHelp(props: {
  parts: Part[];
  needsHelp: NeedsHelpLine[];
  want: Want;
  picked: Part["id"][];
  onChanged: (notice?: string) => void;
}) {
  const { needsHelp, want, picked, onChanged } = props;
  // A gone Part's answers are its Warning's: Try again is for the `needs_help` ones.
  const parts = props.parts.filter((part) => part.state === "needs_help");
  // A failed pick waits for the person: trying again means Bowerbird chooses this time.
  const pickFailed = parts.length > 0 && parts.every((part) => picked.includes(part.id));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  if (parts.length === 0 && needsHelp.length === 0) return null;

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
      <NeedsHelpCauses needsHelp={needsHelp} parts={props.parts} show={isShow(want.title.kind)} />
      {parts.length > 0 && (
        <button type="button" className="primary" disabled={busy} onClick={() => void tryAgain()}>
          {pickFailed ? RELEASE_CHOICE_LABEL.best : "Try again"}
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </section>
  );
}

/** Refusals by Release name, as Decide matches them, newest first. */
function byRelease(refusals: Refusal[]): [Refusal, ...Refusal[]][] {
  const rows = new Map<string, [Refusal, ...Refusal[]]>();
  for (const refusal of refusals) {
    const name = refusal.release_name.toLowerCase();
    const row = rows.get(name);
    if (row) row.push(refusal);
    else rows.set(name, [refusal]);
  }
  return [...rows.values()];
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
  const rows = byRelease(mine);
  const forgets = offers(want.state, "forget");
  const episodes = parts.some((part) => part.season != null);
  const label = (row: Refusal[]) =>
    episodesLabel(partNumbers(parts.filter((part) => row.some((refusal) => refusal.part_id === part.id))));

  const forget = async (row?: Refusal[]) => {
    setBusy(true);
    setError(undefined);
    const clears = row
      ? row.map((refusal) => ({ part_id: refusal.part_id, refusal_id: refusal.id }))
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
          {rows.map((row) => (
            <tr key={row[0].release_name.toLowerCase()}>
              {episodes && <td data-label="Episode">{label(row)}</td>}
              <td data-label="Release">
                <ReleaseName name={row[0].release_name} />
                {row.some(({ client_download_id: id }) => id && seeding.includes(id)) && (
                  <span className="pill">{DOWNLOAD_WORDS.seeding}</span>
                )}
              </td>
              <td data-label="What happened">{row[0].compared ? <FileCompared compared={row[0].compared} line={row[0].reason} /> : row[0].reason}</td>
              <td data-label="When" className="when">
                <When at={row[0].refused_at} />
              </td>
              {forgets && (
                <td>
                  <button type="button" disabled={busy} onClick={() => void forget(row)}>
                    Forget
                  </button>
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {!forgets ? null : confirm.asking ? (
        <Confirm as="span" action={`Forget ${rows.length} and search`} busy={busy} onConfirm={() => void forget()} onBack={confirm.back} />
      ) : (
        <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
          Forget and search again…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </section>
  );
}
