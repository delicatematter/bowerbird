import { useEffect, useState } from "react";
import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, Pager, announceChange, toOperationError, useAction, useChoices, useLoad } from "../common";
import type { LiveMessage } from "../live";
import { Link, useLocation } from "../router";
import type { Warning, WarningAnswer, WarningListOutput } from "../types";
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
      <p className="muted">
        Dismissing one only takes it off the top of the Library; it stays here until answered, and shows again if it is
        raised again.
      </p>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.items.length === 0 ? (
          <Empty title="Nothing to answer">Bowerbird asks here when it needs a person to decide.</Empty>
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
  const { title } = warning;
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <li className={answered ? "panel warning answered" : "panel warning"}>
      <div className="panel-head">
        <h2>
          <Link to={`/settings/warnings/${warning.id}`}>{WARNING_KIND_LABEL[warning.kind]}</Link>{" "}
          {!compact &&
            (title ? (
              <Link to={warning.want_id ? `/wants/${warning.want_id}` : `/titles/${title.id}`}>
                {title.name}
                {title.year != null && ` (${title.year})`}
              </Link>
            ) : warning.metadata_source ? (
              <Link to="/settings/metadata">{METADATA_SOURCE_LABEL[warning.metadata_source]}</Link>
            ) : (
              <Link to="/settings/disk">{warning.root_id}</Link>
            ))}
          {episodes && <span className="muted"> {episodes}</span>}
        </h2>
        <span className="muted">
          {warning.dismissed && (
            <>
              <span className="pill pill-wait">Dismissed</span>{" "}
            </>
          )}
          <Ago at={warning.raised_at} />
        </span>
      </div>
      <p>{warning.message}</p>
      {answered ? (
        <p className="muted">Answered “{warningAnswerLabel(warning.kind, answered)}”…</p>
      ) : choosing ? (
        <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
      ) : removing ? (
        <p className="confirm" role="alert">
          {title?.kind === "film"
            ? `Remove ${title.name} from the library? Nothing is downloaded for it again.`
            : `Leave these episodes of ${title?.name} out? With nothing else of it on disk, the show leaves the library.`}{" "}
          <button type="button" className="danger" disabled={action.pending} onClick={() => answer("remove")}>
            {WARNING_ANSWER_LABEL.remove}
          </button>{" "}
          <button type="button" disabled={action.pending} onClick={() => setRemoving(false)}>
            Back
          </button>
        </p>
      ) : warning.kind === "scan_refused" ? (
        <p className="muted">
          It closes by itself once a scan of the place succeeds: <Link to="/settings/disk">On disk</Link> says what to do.
        </p>
      ) : warning.kind === "metadata_unavailable" ? (
        <p className="muted">
          It closes by itself once the source answers again; <Link to="/settings/metadata">Metadata</Link> says which sources are in use.
        </p>
      ) : (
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
          {warning.answers.includes("cancel") && (
            <span className="muted">Stopping cancels the Want; what is already in the library stays.</span>
          )}
        </div>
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
      <p>It came from disk, so it has no Profile yet. Which quality should Bowerbird look for?</p>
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
          <Empty title="Nothing to answer here">
            It was answered, or settled by itself. <Link to="/settings/warnings">Every open Warning</Link>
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
          <Link to={`/settings/warnings/${warning.id}`}>
            <b>{WARNING_KIND_LABEL[warning.kind]}</b> {warning.message}
          </Link>
          <span className="muted">
            <Ago at={warning.raised_at} />
          </span>
          <button
            type="button"
            className="link dismiss"
            aria-label={`Dismiss: ${warning.message}`}
            title="Hide it here; it stays open under Settings"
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
