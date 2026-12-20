import { type ReactNode, useEffect, useState } from "react";
import { type OperationError, call } from "../api";
import { PageHead } from "../page-head";
import {
  When,
  Empty,
  ErrorBox,
  Loading,
  NotFound,
  WantPill,
  announceChange,
  libraryTab,
  toOperationError,
  useAction,
  useChoices,
  useLoad,
  useMediaPaths,
  ReleaseName,
  withCode,
} from "../common";
import { COMPARE_PATH, COMPARE_SIDE_WORDS } from "../compare";
import { Confirm, useConfirm } from "../confirm";
import type { LiveMessage } from "../live";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { useFocusBack } from "../panel";
import { ProfileSelect } from "../profile-select";
import { pickAtParts } from "../release-pick";
import { isWantable } from "../rematch";
import { Link, navigate, useLocation } from "../router";
import { ScanButton, refusalWords } from "../scan";
import { TitlePick } from "../title-pick";
import { type Names, TrackerName, useNames } from "../tracker-names";
import { trackerPage, useConfigList } from "./Trackers";
import type { Warning, WarningAnswer, WarningDetail, WarningListOutput } from "../types";
import {
  DOWNLOAD_CLIENT_NAME,
  MATCH_BY_HAND_LABEL,
  METADATA_SOURCE_LABEL,
  PASSWORD_SIGN_IN,
  RELEASE_CHOICE_LABEL,
  WARNING_ANSWER_LABEL,
  capitalized,
  episodesLabel,
  nameAndYear,
  removeTitleQuestion,
  partNumbers,
  warningAnswerLabel,
  warningWord,
} from "../words";

const warningsChanged = (change: LiveMessage) =>
  change.kind === "event" && change.event.name.startsWith("warning_");

/** Also what moves a linked `title_want`'s state, while one is shown. */
const shownChanged = (change: LiveMessage, warnings: WarningDetail[]) =>
  warningsChanged(change) ||
  (warnings.some((warning) => warning.title_want) &&
    (change.kind === "event" ? change.event.name !== "feed_gap" : change.kind === "nudge" && change.nudge.name === "job"));

export const WARNINGS_PATH = "/settings/warnings";

/** Open Warnings nobody dismissed: what the header's Warnings entry counts. */
export function useOpenWarnings(): number {
  const shown = useLoad(
    "warning_list:shown",
    () => call<WarningListOutput>("warning_list", { dismissed: false, limit: 1 }),
    warningsChanged,
  );
  return shown.status === "ready" ? shown.value.total : 0;
}

/** How many are dismissed; `useOpenWarnings` counts those not dismissed. */
function useDismissedWarnings(): number {
  const aside = useLoad(
    "warning_list:aside",
    () => call<WarningListOutput>("warning_list", { dismissed: true, limit: 1 }),
    warningsChanged,
  );
  return aside.status === "ready" ? aside.value.total : 0;
}

/**
 * Warnings dismissed or restored here leave the list at the click; the stream's Event then
 * re-reads it. A failed call brings them back. `reset` changing drops both.
 */
function useHiddenAtClick<W extends Warning>(items: W[] | undefined, reset?: unknown) {
  const [gone, setGone] = useState<string[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  // Forget it once a re-read drops it, so a Warning raised again shows.
  useEffect(() => {
    if (items) setGone((now) => now.filter((id) => items.some((w) => w.id === id)));
  }, [items]);
  useEffect(() => {
    setGone([]);
    setFailed(undefined);
  }, [reset]);
  const send = (ids: string[], input: Record<string, unknown>) => {
    setGone((now) => [...now, ...ids]);
    setFailed(undefined);
    call("warning_dismiss", input).then(announceChange, (e: unknown) => {
      setGone((now) => now.filter((id) => !ids.includes(id)));
      setFailed(toOperationError(e));
    });
  };
  return { shown: items?.filter((w) => !gone.includes(w.id)) ?? [], send, failed };
}

const PAGE = 50;
const PATH = WARNINGS_PATH;
const DISMISSED = "dismissed";

/** Open Warnings the navigation counts, or with the filter the dismissed ones. */
export function Warnings() {
  const { query } = useLocation();
  const dismissed = query.get("show") === DISMISSED;
  const list = usePagedList<WarningDetail, WarningListOutput>({
    key: `warning_list:${dismissed}`,
    page: PAGE,
    read: (offset, limit) => call<WarningListOutput>("warning_list", { dismissed, offset, limit }),
    rereadOn: shownChanged,
    idOf: (warning) => warning.id,
  });
  const open = useOpenWarnings();
  const aside = useDismissedWarnings();
  const names = useNames();
  const { shown, send, failed } = useHiddenAtClick(list.items, dismissed);
  const filters = [
    { on: !dismissed, label: "Shown", count: open, to: PATH },
    { on: dismissed, label: "Dismissed", count: aside, to: `${PATH}?show=${DISMISSED}` },
  ];
  return (
    <section>
      <PageHead
        title="Warnings"
        actions={
          !dismissed &&
          shown.length > 0 && (
            <button type="button" onClick={() => send(shown.map((w) => w.id), {})}>
              Dismiss all
            </button>
          )
        }
        tabs={
          <div className="segmented" role="group" aria-label="Show">
            {filters.map(({ on, label, count, to }) => (
              <button key={label} type="button" className={on ? "on" : undefined} aria-pressed={on} onClick={() => navigate(to)}>
                {label}
                <span className="figure tab-count">{count}</span>
              </button>
            ))}
          </div>
        }
      />
      {failed && <ErrorBox error={failed} />}
      {list.error && <ErrorBox error={list.error} />}
      {!list.items && list.loading && <Loading />}
      {list.items &&
        (shown.length === 0 ? (
          <Empty title={dismissed ? "No dismissed Warnings" : "No Warnings"} />
        ) : (
          <ul className="warnings">
            {shown.map((warning) => {
              const about = `${aboutWords(warning, names)} ${warningWord(warning)}`;
              return (
                <WarningItem
                  key={warning.id}
                  warning={warning}
                  control={
                    dismissed ? (
                      <button type="button" aria-label={`Restore ${about}`} onClick={() => send([warning.id], { warning_id: warning.id, undo: true })}>
                        Restore
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="dismiss"
                        title="Dismiss"
                        aria-label={`Dismiss ${about}`}
                        onClick={() => send([warning.id], { warning_id: warning.id })}
                      >
                        ×
                      </button>
                    )
                  }
                />
              );
            })}
          </ul>
        ))}
      {shown.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

/** What a Warning is about, by name, linked to its page: a Title, Metadata source, Tracker or Media path. */
export function WarningSubject({ warning }: { warning: Warning }) {
  const trackers = useConfigList("tracker");
  const { title } = warning;
  if (title) {
    return (
      <Link to={warning.want_id ? `/wants/${warning.want_id}` : `/titles/${title.id}`}>{titleWords(warning)}</Link>
    );
  }
  if (warning.metadata_source) {
    return <Link to="/settings/metadata">{METADATA_SOURCE_LABEL[warning.metadata_source]}</Link>;
  }
  if (warning.indexer_id) {
    const saved = trackers.status === "ready" && !!trackers.value.kinds[0]?.items.some((item) => item.id === warning.indexer_id);
    return (
      <Link to={saved ? trackerPage(warning.indexer_id) : "/settings/trackers"}>
        <TrackerName id={warning.indexer_id} />
      </Link>
    );
  }
  if (warning.kind === "client_unavailable") return <Link to="/settings/downloads">{DOWNLOAD_CLIENT_NAME}</Link>;
  if (warning.kind === "history_unreadable") return <Link to={COMPARE_PATH}>{historySource(warning)}</Link>;
  if (warning.kind === "unknown_key") return <code>{warning.reason}</code>;
  if (warning.kind === "no_media_path") return <Link to="/settings/storage">{unplacedWords(warning)}</Link>;
  if (warning.kind === "metadata_expired") return <Link to="/settings/metadata">{EXPIRED_SUBJECT}</Link>;
  if (warning.kind === "password_sign_in") {
    return (
      <Link to={`/settings/account?key=${PASSWORD_SIGN_IN}`}>
        <code>{PASSWORD_SIGN_IN}</code>
      </Link>
    );
  }
  return <Link to={libraryTab(warning.media_path_id ?? "")}>{warning.media_path_id}</Link>;
}

/** A `metadata_expired`'s subject: the Titles' stored metadata, named in its `titles`. */
const EXPIRED_SUBJECT = "Metadata";

/** A `history_unreadable`'s source, named in its `reason`: "Sonarr". */
function historySource(warning: Warning): string {
  const source = warning.reason;
  return source === "sonarr" || source === "radarr" ? COMPARE_SIDE_WORDS[source] : "";
}

/** A `no_media_path`'s cause, "films" or "shows", as a subject: "Films". */
function unplacedWords(warning: Warning): string {
  return capitalized(warning.reason ?? "");
}

/** A Media path's path as Config gives it now. */
function MediaPathPath({ mediaPathId }: { mediaPathId: string }) {
  const media_paths = useMediaPaths();
  const path = media_paths.status === "ready" ? media_paths.value.media_paths.find((media_path) => media_path.media_path_id === mediaPathId)?.path : undefined;
  if (!path) return null;
  return (
    <>
      <dt>Path</dt>
      <dd>
        <code>{path}</code>
      </dd>
    </>
  );
}

/** A refusal in the Library head's words while the Media path keeps it; the Warning's own reason otherwise. */
function RefusalReason({ mediaPathId, reason }: { mediaPathId: string; reason: string }) {
  const media_paths = useMediaPaths();
  const refused = media_paths.status === "ready" ? media_paths.value.media_paths.find((media_path) => media_path.media_path_id === mediaPathId)?.refused : undefined;
  return <>{refused ? refusalWords(refused) : reason}</>;
}

export function WarningPill({ warning }: { warning: Warning }) {
  return <span className="pill pill-trouble">{warningWord(warning)}</span>;
}

/** One Warning and its answers; `control` (dismiss or restore) takes the place of its Dismissed pill. */
export function WarningItem({ warning, compact, control }: { warning: WarningDetail; compact?: boolean; control?: ReactNode }) {
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <li className="panel warning">
      <div className="panel-head">
        <h2>
          {!compact && (
            <>
              <WarningSubject warning={warning} />{" "}
            </>
          )}
          <WarningPill warning={warning} />
        </h2>
        {control ?? (warning.dismissed && <span className="pill">Dismissed</span>)}
      </div>
      <dl className="facts">
        {warning.media_path_id && <MediaPathPath mediaPathId={warning.media_path_id} />}
        {episodes && (
          <>
            <dt>Episodes</dt>
            <dd>{episodes}</dd>
          </>
        )}
        {warning.paths.length > 0 && (
          <>
            <dt>{warning.kind === "videos_beside" ? "Videos" : warning.kind === "file_incomplete" || warning.kind === "file_longer" ? "File" : warning.paths.length === 1 ? "Path" : "Paths"}</dt>
            <dd className="lines">
              {warning.paths.map((path) => (
                <code key={path}>{path}</code>
              ))}
            </dd>
          </>
        )}
        {warning.titles && warning.titles.length > 0 && (
          <>
            <dt>{warning.kind === "not_merged" ? "Same as" : "Titles"}</dt>
            <dd>
              {warning.titles.map((title, at) => (
                <span key={title.id}>
                  {at > 0 && ", "}
                  <Link to={`/titles/${title.id}`}>{title.name}</Link>
                </span>
              ))}
            </dd>
          </>
        )}
        {warning.release_name && (
          <>
            <dt>Release</dt>
            <dd>
              <ReleaseName name={warning.release_name} />
            </dd>
          </>
        )}
        {warning.reason && !["no_media_path", "unknown_key"].includes(warning.kind) && (
          <>
            <dt>{warning.kind === "no_match" ? "Tried" : "Reason"}</dt>
            <dd>
              {warning.kind === "scan_refused" && warning.media_path_id ? (
                <RefusalReason mediaPathId={warning.media_path_id} reason={warning.reason} />
              ) : warning.kind === "relay_too_old" ? (
                withCode(warning.reason)
              ) : (
                warning.reason
              )}
            </dd>
          </>
        )}
        <dt>{warning.kind === "indexer_failing" || warning.kind === "client_unavailable" ? "Since" : "Raised"}</dt>
        <dd>
          <When at={warning.raised_at} />
        </dd>
      </dl>
      <WarningAnswers warning={warning} />
    </li>
  );
}

/**
 * A Warning's answers, the same wherever it shows. One sent shows at once; the list drops
 * the Warning when the server agrees.
 */
function WarningAnswers({ warning }: { warning: WarningDetail }) {
  const action = useAction();
  const [sent, setSent] = useState<WarningAnswer>();
  // Wanting a gone file again on a Title only a scan adopted asks for a Profile; an incomplete one takes the asker's.
  const [choosing, setChoosing] = useState(false);
  const confirm = useConfirm();
  const removing = confirm.asking === true;
  const want = warning.title_want;
  const needsProfile = warning.kind === "file_gone" && !want && warning.title?.profile_id == null;
  const answer = (choice: WarningAnswer, profile_id?: string) => {
    if (choice === "want" && needsProfile && !profile_id) {
      setChoosing(true);
      return;
    }
    if (choice === "remove" && !removing) {
      confirm.ask(true);
      return;
    }
    setSent(choice);
    action.run(
      () => call("warning_answer", { warning_id: warning.id, answer: choice, profile_id }),
      () => {
        setChoosing(false);
        confirm.done();
      },
    );
  };
  const [picking, setPicking] = useState(false);
  const refusedPath = warning.kind === "scan_refused" ? warning.media_path_id : undefined;
  const pickable = warning.kind === "file_incomplete" && warning.title && isWantable(warning.title) ? warning.title : undefined;
  // Failed: the answers come back, with the error beside them. One the Warning no longer takes was settled.
  const answered = action.error || !sent || !warning.answers.includes(sent) ? undefined : sent;
  const unmatched = warning.kind === "no_match" ? warning.want_id : undefined;
  if (!want && warning.answers.length === 0 && !refusedPath && !pickable && !unmatched) return null;
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <div className={choosing || removing || picking || action.error ? "warning-answers open" : "warning-answers"}>
      {answered ? (
        <p className="muted">{warningAnswerLabel(warning.kind, answered)}…</p>
      ) : picking && pickable ? (
        <TitlePick title={pickable} parts={warning.parts} at={pickAtParts(warning.parts)} onClose={() => setPicking(false)} />
      ) : choosing ? (
        <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
      ) : removing ? (
        <Confirm action={WARNING_ANSWER_LABEL.remove} busy={action.pending} onConfirm={() => answer("remove")} onBack={confirm.back}>
          {warning.title?.kind === "film"
            ? removeTitleQuestion(warning.title, undefined, Boolean(want))
            : `Leave ${episodes || "these episodes"} out? With nothing else on disk, the show goes.`}
        </Confirm>
      ) : (
        <div className="actions">
          {want && <WantPill state={want.state} kind={warning.title?.kind} to={`/wants/${want.id}`} />}
          {warning.answers.map((choice) => (
            <button
              key={choice}
              ref={choice === "remove" ? confirm.opener : undefined}
              type="button"
              className={choice === "cancel" || choice === "remove" ? undefined : "primary"}
              disabled={action.pending}
              onClick={() => answer(choice)}
            >
              {warningAnswerLabel(warning.kind, choice)}
              {choice === "remove" && "…"}
            </button>
          ))}
          {refusedPath && <ScanButton mediaPath={refusedPath} />}
          {unmatched && (
            <Link className="button" to={`/wants/${unmatched}`}>
              {MATCH_BY_HAND_LABEL}
            </Link>
          )}
          {pickable && (
            <button type="button" onClick={() => setPicking(true)}>
              {RELEASE_CHOICE_LABEL.pick}
            </button>
          )}
        </div>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** `want` on a `file_incomplete`, beside its file on the Title page. */
export function WantFileAgain({ warning, about }: { warning: Warning; about?: string }) {
  const action = useAction();
  return (
    <>
      <button
        type="button"
        aria-label={about && `${WARNING_ANSWER_LABEL.want} ${about}`}
        disabled={action.pending}
        onClick={() => action.run(() => call("warning_answer", { warning_id: warning.id, answer: "want" }))}
      >
        {WARNING_ANSWER_LABEL.want}
      </button>
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Each Part whose file never finished, to the `file_incomplete` that takes `want` for it. */
export function wantableAgain(warnings: Warning[] | undefined): Map<string, Warning> {
  const again = new Map<string, Warning>();
  for (const warning of warnings ?? []) {
    if (warning.answers.includes("want")) for (const part of warning.parts) again.set(part.id, warning);
  }
  return again;
}

function ProfilePick({ onPick, onCancel }: { onPick: (profileId: string) => void; onCancel: () => void }) {
  const choices = useChoices();
  const [picked, setPicked] = useState<string>();
  const panel = useFocusBack<HTMLDivElement>();
  const chosen = choices.status === "ready" ? (picked ?? choices.value.new_want_profile_id) : undefined;
  // One root through loading, so `useFocusBack` finds the panel's parent: no early returns.
  return (
    <div ref={panel} className="profile-pick">
      {choices.status === "loading" && <Loading />}
      {choices.status === "failed" && <ErrorBox error={choices.error} />}
      {chosen !== undefined && (
        <>
          <ProfileSelect value={chosen} onChange={setPicked} />
          <div className="actions">
            <button type="button" className="primary" onClick={() => onPick(chosen)}>
              {WARNING_ANSWER_LABEL.want}
            </button>
            <button type="button" onClick={onCancel}>
              Back
            </button>
          </div>
        </>
      )}
    </div>
  );
}

/** One Warning's own page, where it is answered as in the list. */
export function WarningPage({ warningId }: { warningId: string }) {
  const loaded = useLoad(
    `warning_get:${warningId}`,
    () => call<WarningDetail>("warning_get", { warning_id: warningId }),
    (change, warning) => shownChanged(change, [warning]),
  );
  // warning_get cannot tell a closed Warning from one that never was.
  if (loaded.status === "failed" && loaded.error.kind === "not_found") return <NotFound back={{ to: WARNINGS_PATH, label: "Warnings" }} />;
  return (
    <section>
      <PageHead title="Warning" />
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && (
        <ul className="warnings">
          <WarningItem warning={loaded.value} />
        </ul>
      )}
    </section>
  );
}

/** "Heat (1995)". */
function titleWords(warning: Warning): string {
  const { title } = warning;
  if (!title) return "";
  return nameAndYear(title.name, title.year);
}

/** The subject in words: "Severance (2022) S01E02", "TMDB", a Tracker or a Media path. */
function aboutWords(warning: Warning, names: Names): string {
  if (warning.title) return [titleWords(warning), episodesLabel(partNumbers(warning.parts))].filter(Boolean).join(" ");
  if (warning.metadata_source) return METADATA_SOURCE_LABEL[warning.metadata_source];
  if (warning.kind === "client_unavailable") return DOWNLOAD_CLIENT_NAME;
  if (warning.kind === "history_unreadable") return historySource(warning);
  if (warning.kind === "unknown_key") return warning.reason ?? "";
  if (warning.kind === "no_media_path") return unplacedWords(warning);
  if (warning.kind === "metadata_expired") return EXPIRED_SUBJECT;
  if (warning.kind === "password_sign_in") return PASSWORD_SIGN_IN;
  if (warning.indexer_id) return names.tracker(warning.indexer_id);
  return warning.media_path_id ?? "";
}
