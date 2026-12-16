import { type ReactNode, useEffect, useState } from "react";
import { type OperationError, call } from "../api";
import {
  Ago,
  Empty,
  ErrorBox,
  Loading,
  Pager,
  WantPill,
  announceChange,
  libraryTab,
  toOperationError,
  useAction,
  useChoices,
  useLoad,
  useMediaPaths,
  usePage,
} from "../common";
import { COMPARE_PATH, COMPARE_SIDE_WORDS } from "../compare";
import { Confirm, useConfirm } from "../confirm";
import type { LiveMessage } from "../live";
import { ProfileSelect } from "../profile-select";
import { Link, navigate, useLocation } from "../router";
import { type Names, TrackerName, useNames } from "../tracker-names";
import { trackerPage, useConfigList } from "./Trackers";
import type { Warning, WarningAnswer, WarningDetail, WarningListOutput } from "../types";
import {
  METADATA_SOURCE_LABEL,
  WARNING_ANSWER_LABEL,
  episodesLabel,
  errorWords,
  nameAndYear,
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

/** Open Warnings nobody dismissed: what the header and the side list count. */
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
const PATH = "/settings/warnings";
const DISMISSED = "dismissed";

/** Open Warnings the navigation counts, or with the filter the dismissed ones. */
export function Warnings() {
  const page = usePage();
  const { query } = useLocation();
  const dismissed = query.get("show") === DISMISSED;
  const loaded = useLoad(
    `warning_list:${dismissed}:${page}`,
    () => call<WarningListOutput>("warning_list", { dismissed, offset: page * PAGE, limit: PAGE }),
    (change, { items }) => shownChanged(change, items),
  );
  const open = useOpenWarnings();
  const aside = useDismissedWarnings();
  const names = useNames();
  const { shown, send, failed } = useHiddenAtClick(loaded.status === "ready" ? loaded.value.items : undefined, dismissed);
  const filters = [
    { on: !dismissed, label: "Shown", count: open, to: PATH },
    { on: dismissed, label: "Dismissed", count: aside, to: `${PATH}?show=${DISMISSED}` },
  ];
  return (
    <section>
      <div className="page-head warnings-head">
        <h1>Warnings</h1>
        <div className="segmented" role="group" aria-label="Show">
          {filters.map(({ on, label, count, to }) => (
            <button key={label} type="button" className={on ? "on" : undefined} aria-pressed={on} onClick={() => navigate(to)}>
              {label}
              <span className="figure tab-count">{count}</span>
            </button>
          ))}
        </div>
        {!dismissed && shown.length > 0 && (
          <button type="button" className="dismiss-all" onClick={() => send(shown.map((w) => w.id), {})}>
            Dismiss all
          </button>
        )}
      </div>
      {failed && <ErrorBox error={failed} />}
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (shown.length === 0 ? (
          <Empty title={dismissed ? "Nothing dismissed" : "Nothing to answer"} />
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
      {loaded.status === "ready" && <Pager path={PATH} page={page} pages={Math.ceil(loaded.value.total / PAGE)} />}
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
  if (warning.kind === "client_unavailable") return <Link to="/settings/downloads">{DOWNLOAD_CLIENT}</Link>;
  if (warning.kind === "history_unreadable") return <Link to={COMPARE_PATH}>{historySource(warning)}</Link>;
  if (warning.kind === "no_media_path") return <Link to="/settings/library">{unplacedWords(warning)}</Link>;
  return <Link to={libraryTab(warning.media_path_id ?? "")}>{warning.media_path_id}</Link>;
}

const DOWNLOAD_CLIENT = "Download client";

/** A `history_unreadable`'s source, named in its `reason`: "Sonarr". */
function historySource(warning: Warning): string {
  const source = warning.reason;
  return source === "sonarr" || source === "radarr" ? COMPARE_SIDE_WORDS[source] : "";
}

/** A `no_media_path`'s cause, "films" or "shows", as a subject: "Films". */
function unplacedWords(warning: Warning): string {
  const cause = warning.reason ?? "";
  return cause.charAt(0).toUpperCase() + cause.slice(1);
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
            <dt>{warning.kind === "videos_beside" ? "Videos" : warning.kind === "file_incomplete" ? "File" : warning.paths.length === 1 ? "Path" : "Paths"}</dt>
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
              <code>{warning.release_name}</code>
            </dd>
          </>
        )}
        {warning.reason && warning.kind !== "no_media_path" && (
          <>
            <dt>Reason</dt>
            <dd>{warning.reason}</dd>
          </>
        )}
        <dt>{warning.kind === "indexer_failing" || warning.kind === "client_unavailable" ? "Since" : "Raised"}</dt>
        <dd>
          <Ago at={warning.raised_at} />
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
  // Wanting again a Title only a scan adopted needs a Profile to look for.
  const [choosing, setChoosing] = useState(false);
  const confirm = useConfirm();
  const removing = confirm.asking === true;
  const want = warning.title_want;
  const needsProfile = !want && warning.title?.profile_id == null;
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
  // Failed: the answers come back, with the error beside them.
  const answered = action.error ? undefined : sent;
  if (!want && warning.answers.length === 0) return null;
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <div className={choosing || removing || action.error ? "warning-answers open" : "warning-answers"}>
      {answered ? (
        <p className="muted">{warningAnswerLabel(warning.kind, answered)}…</p>
      ) : choosing ? (
        <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
      ) : removing ? (
        <Confirm back="Back" busy={action.pending} onBack={confirm.back}>
          {warning.title?.kind === "film"
            ? `Remove ${warning.title.name}? Nothing more is downloaded for it.`
            : `Leave ${episodes || "these episodes"} out? With nothing else on disk, the show goes.`}{" "}
          <button type="button" className="danger" disabled={action.pending} onClick={() => answer("remove")}>
            {WARNING_ANSWER_LABEL.remove}
          </button>
        </Confirm>
      ) : (
        <div className="actions">
          {want && <WantPill state={want.state} to={`/wants/${want.id}`} />}
          {warning.answers.map((choice) => (
            <button
              key={choice}
              ref={choice === "remove" ? confirm.opener : undefined}
              type="button"
              className={choice === "cancel" ? "danger" : choice === "remove" ? undefined : "primary"}
              disabled={action.pending}
              onClick={() => answer(choice)}
            >
              {warningAnswerLabel(warning.kind, choice)}
              {choice === "remove" && "…"}
            </button>
          ))}
        </div>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

function ProfilePick({ onPick, onCancel }: { onPick: (profileId: string) => void; onCancel: () => void }) {
  const choices = useChoices();
  const [picked, setPicked] = useState<string>();
  if (choices.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  const chosen = picked ?? choices.value.new_want_profile_id;
  return (
    <div className="profile-pick">
      <ProfileSelect value={chosen} onChange={setPicked} />
      <div className="actions">
        <button type="button" className="primary" onClick={() => onPick(chosen)}>
          {WARNING_ANSWER_LABEL.want}
        </button>
        <button type="button" onClick={onCancel}>
          Back
        </button>
      </div>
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
  return (
    <section>
      <div className="page-head">
        <h1>Warning</h1>
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" &&
        (loaded.error.kind === "not_found" ? (
          <Empty title="Warning closed">
            <Link to="/settings/warnings">Open Warnings</Link>
          </Empty>
        ) : (
          <ErrorBox error={loaded.error} />
        ))}
      {loaded.status === "ready" && (
        <ul className="warnings">
          <WarningItem warning={loaded.value} />
        </ul>
      )}
    </section>
  );
}

const LINES = 4;

/** Open Warnings not dismissed, newest first, a line each; nothing at all when there are none. */
export function WarningLines() {
  const loaded = useLoad(
    "warning_list:lines",
    () => call<WarningListOutput>("warning_list", { dismissed: false, newest_first: true, limit: LINES }),
    (change, { items }) => shownChanged(change, items),
  );
  const names = useNames();
  const { shown: lines, send, failed } = useHiddenAtClick(loaded.status === "ready" ? loaded.value.items : undefined);
  if (loaded.status !== "ready") return null;
  const more = loaded.value.total - loaded.value.items.length;
  if (lines.length === 0 && more <= 0 && !failed) return null;
  return (
    <ul className="warning-lines" aria-label="Warnings">
      {lines.map((warning) => (
        <li key={warning.id} className="warning-line">
          <Link to={`/settings/warnings/${warning.id}`}>{aboutWords(warning, names)}</Link>
          <WarningPill warning={warning} />
          <span className="muted">
            <Ago at={warning.raised_at} />
          </span>
          <WarningAnswers warning={warning} />
          <button
            type="button"
            className="link dismiss"
            title="Dismiss"
            aria-label={`Dismiss ${aboutWords(warning, names)} ${warningWord(warning)}`}
            onClick={() => send([warning.id], { warning_id: warning.id })}
          >
            ×
          </button>
        </li>
      ))}
      {more > 0 && (
        <li className="warning-line">
          <Link to="/settings/warnings">{more} more</Link>
        </li>
      )}
      {failed && (
        <li className="warning-line trouble" role="alert">
          Dismissing failed: {errorWords(failed)}
        </li>
      )}
    </ul>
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
  if (warning.kind === "client_unavailable") return DOWNLOAD_CLIENT;
  if (warning.kind === "history_unreadable") return historySource(warning);
  if (warning.kind === "no_media_path") return unplacedWords(warning);
  if (warning.indexer_id) return names.tracker(warning.indexer_id);
  return warning.media_path_id ?? "";
}
