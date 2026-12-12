import { useEffect, useState } from "react";
import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, Pager, announceChange, toOperationError, useAction, useChoices, useLoad } from "../common";
import type { LiveMessage } from "../live";
import { Link, useLocation } from "../router";
import type { Warning, WarningAnswer, WarningKind, WarningListOutput } from "../types";
import {
  METADATA_SOURCE_LABEL,
  WARNING_ANSWER_LABEL,
  WARNING_KIND_LABEL,
  episodesLabel,
  partNumbers,
  profileWords,
  warningAnswerLabel,
} from "../words";

export const warningsChanged = (change: LiveMessage) =>
  change.kind === "event" && change.event.name.startsWith("warning_");

const PAGE = 50;

export function Warnings() {
  const { query } = useLocation();
  const page = Math.max(0, Number(query.get("page") ?? 1) - 1) || 0;
  const loaded = useLoad(
    `warning_list:${page}`,
    () => call<WarningListOutput>("warning_list", { offset: page * PAGE, limit: PAGE }),
    warningsChanged,
  );
  return (
    <section>
      <div className="page-head">
        <h1>Warnings</h1>
        {loaded.status === "ready" && <span className="count">{loaded.value.total} to answer</span>}
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.items.length === 0 ? (
          <Empty title="Nothing to answer" />
        ) : (
          <ul className="warnings">
            {loaded.value.items.map((warning) => (
              <WarningItem key={warning.id} warning={warning} />
            ))}
          </ul>
        ))}
      {loaded.status === "ready" && (
        <Pager path="/settings/warnings" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />
      )}
    </section>
  );
}

/** What a Warning is about, by name, linked to its page: a Title, Metadata source, Indexer or Root. */
export function WarningSubject({ warning }: { warning: Warning }) {
  const { title } = warning;
  if (title) {
    return (
      <Link to={warning.want_id ? `/wants/${warning.want_id}` : `/titles/${title.id}`}>{titleWords(warning)}</Link>
    );
  }
  if (warning.metadata_source) {
    return <Link to="/settings/metadata">{METADATA_SOURCE_LABEL[warning.metadata_source]}</Link>;
  }
  if (warning.indexer_id) return <Link to="/settings/indexers">{warning.indexer_id}</Link>;
  return <Link to="/settings/disk">{warning.root_id}</Link>;
}

export function WarningPill({ kind }: { kind: WarningKind }) {
  return <span className="pill pill-trouble">{WARNING_KIND_LABEL[kind]}</span>;
}

/** One Warning and its answers. An answer shows at once; the list drops it when the server agrees. */
export function WarningItem({ warning, compact }: { warning: Warning; compact?: boolean }) {
  const action = useAction();
  const [sent, setSent] = useState<WarningAnswer>();
  // Wanting again a Title only a scan adopted needs a Profile to look for.
  const [choosing, setChoosing] = useState(false);
  const [removing, setRemoving] = useState(false);
  const needsProfile = warning.title?.profile_id == null;
  const answer = (choice: WarningAnswer, profile_id?: string) => {
    if (choice === "want" && needsProfile && !profile_id) {
      setChoosing(true);
      return;
    }
    if (choice === "remove" && !removing) {
      setRemoving(true);
      return;
    }
    setSent(choice);
    action.run(
      () => call("warning_answer", { warning_id: warning.id, answer: choice, profile_id }),
      () => {
        setChoosing(false);
        setRemoving(false);
      },
    );
  };
  // Failed: the answers come back, with the error beside them.
  const answered = action.error ? undefined : sent;
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <li className={answered ? "panel warning answered" : "panel warning"}>
      <div className="panel-head">
        <h2>
          {!compact && (
            <>
              <WarningSubject warning={warning} />{" "}
            </>
          )}
          <WarningPill kind={warning.kind} />
        </h2>
        {warning.dismissed && <span className="pill pill-wait">Dismissed</span>}
      </div>
      <dl className="facts">
        {episodes && (
          <>
            <dt>Episodes</dt>
            <dd>{episodes}</dd>
          </>
        )}
        {warning.paths.length > 0 && (
          <>
            <dt>{warning.kind === "videos_beside" ? "Videos" : warning.paths.length === 1 ? "Path" : "Paths"}</dt>
            <dd className="paths">
              {warning.paths.map((path) => (
                <code key={path}>{path}</code>
              ))}
            </dd>
          </>
        )}
        {warning.reason && (
          <>
            <dt>Reason</dt>
            <dd>{warning.reason}</dd>
          </>
        )}
        <dt>{warning.kind === "indexer_failing" ? "Since" : "Raised"}</dt>
        <dd>
          <Ago at={warning.raised_at} />
        </dd>
      </dl>
      {answered ? (
        <p className="muted">{warningAnswerLabel(warning.kind, answered)}…</p>
      ) : choosing ? (
        <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
      ) : removing ? (
        <p className="confirm" role="alert">
          {warning.title?.kind === "film"
            ? `Remove ${warning.title.name}? Nothing more is downloaded for it.`
            : `Leave ${episodes || "these episodes"} out? With nothing else on disk, the show goes.`}{" "}
          <button type="button" className="danger" disabled={action.pending} onClick={() => answer("remove")}>
            {WARNING_ANSWER_LABEL.remove}
          </button>{" "}
          <button type="button" disabled={action.pending} onClick={() => setRemoving(false)}>
            Back
          </button>
        </p>
      ) : (
        warning.answers.length > 0 && (
          <div className="actions">
            {warning.answers.map((choice) => (
              <button
                key={choice}
                type="button"
                className={choice === "cancel" ? "danger" : choice === "remove" ? undefined : "primary"}
                disabled={action.pending}
                onClick={() => answer(choice)}
              >
                {warningAnswerLabel(warning.kind, choice)}
                {((choice === "want" && needsProfile) || choice === "remove") && "…"}
              </button>
            ))}
          </div>
        )
      )}
      {action.error && <ErrorBox error={action.error} />}
    </li>
  );
}

function ProfilePick({ onPick, onCancel }: { onPick: (profileId: string) => void; onCancel: () => void }) {
  const choices = useChoices();
  const [picked, setPicked] = useState<string>();
  if (choices.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  const { profiles, defaultProfileId } = choices.value;
  const chosen = picked ?? profiles.find((p) => p.id === defaultProfileId)?.id ?? profiles[0]?.id;
  return (
    <div className="profile-pick">
      <p>Profile</p>
      <div className="choices" role="radiogroup" aria-label="Profile">
        {profiles.map((p) => (
          <label key={p.id} className={p.id === chosen ? "choice on" : "choice"}>
            <input type="radio" checked={p.id === chosen} onChange={() => setPicked(p.id)} />
            <span className="choice-name">{p.id}</span>
            <span className="choice-words">{profileWords(p)}</span>
          </label>
        ))}
      </div>
      <div className="actions">
        <button type="button" className="primary" disabled={!chosen} onClick={() => chosen && onPick(chosen)}>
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
    () => call<Warning>("warning_get", { warning_id: warningId }),
    warningsChanged,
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
    warningsChanged,
  );
  // Hidden at the click; the stream's warning_dismissed then re-reads the list.
  const [gone, setGone] = useState<string[]>([]);
  const [failed, setFailed] = useState<string>();
  // Once a re-read no longer lists it, forget it, so a Warning raised again shows.
  const items = loaded.status === "ready" ? loaded.value.items : undefined;
  useEffect(() => {
    if (items) setGone((now) => now.filter((id) => items.some((w) => w.id === id)));
  }, [items]);
  if (loaded.status !== "ready") return null;
  const lines = loaded.value.items.filter((w) => !gone.includes(w.id));
  const more = loaded.value.total - loaded.value.items.length;
  if (lines.length === 0 && more <= 0 && !failed) return null;
  const dismiss = (warning: Warning) => {
    setGone((now) => [...now, warning.id]);
    setFailed(undefined);
    call("warning_dismiss", { warning_id: warning.id }).then(announceChange, (e: unknown) => {
      setGone((now) => now.filter((id) => id !== warning.id));
      setFailed(toOperationError(e).message);
    });
  };
  return (
    <ul className="warning-lines" aria-label="Warnings">
      {lines.map((warning) => (
        <li key={warning.id} className="warning-line">
          <Link to={`/settings/warnings/${warning.id}`}>{aboutWords(warning)}</Link>
          <WarningPill kind={warning.kind} />
          <span className="muted">
            <Ago at={warning.raised_at} />
          </span>
          <LineAnswers warning={warning} />
          <button
            type="button"
            className="link dismiss"
            aria-label={`Dismiss ${aboutWords(warning)} ${WARNING_KIND_LABEL[warning.kind]}`}
            title="Dismiss"
            onClick={() => dismiss(warning)}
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
          Dismissing failed: {failed}
        </li>
      )}
    </ul>
  );
}

/** "Heat (1995)". */
function titleWords(warning: Warning): string {
  const { title } = warning;
  if (!title) return "";
  return `${title.name}${title.year != null ? ` (${title.year})` : ""}`;
}

/** The subject in words: "Severance (2022) S01E02", "TMDB", an Indexer or a Root. */
function aboutWords(warning: Warning): string {
  if (warning.title) return [titleWords(warning), episodesLabel(partNumbers(warning.parts))].filter(Boolean).join(" ");
  if (warning.metadata_source) return METADATA_SOURCE_LABEL[warning.metadata_source];
  return warning.indexer_id ?? warning.root_id ?? "";
}

/**
 * A line's answers as buttons. One that asks first (a Profile to want it with, or a confirmation
 * to remove) opens the Warning's page, where it is answered as in the list.
 */
function LineAnswers({ warning }: { warning: Warning }) {
  const action = useAction();
  const asksFirst = (choice: WarningAnswer) =>
    choice === "remove" || (choice === "want" && warning.title?.profile_id == null);
  if (warning.answers.length === 0) return null;
  return (
    <span className="line-answers">
      {warning.answers.map((choice) =>
        asksFirst(choice) ? (
          <Link key={choice} to={`/settings/warnings/${warning.id}`} className="line-action">
            {warningAnswerLabel(warning.kind, choice)}
          </Link>
        ) : (
          <button
            key={choice}
            type="button"
            className="link line-action"
            disabled={action.pending}
            onClick={() =>
              action.run(() => call("warning_answer", { warning_id: warning.id, answer: choice }))
            }
          >
            {warningAnswerLabel(warning.kind, choice)}
          </button>
        ),
      )}
      {action.error && <span className="trouble">{action.error.message}</span>}
    </span>
  );
}
