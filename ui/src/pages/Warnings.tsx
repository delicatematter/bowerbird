import { useState } from "react";
import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, Pager, useAction, useChoices, useLoad } from "../common";
import type { LiveMessage } from "../live";
import { Link, useLocation } from "../router";
import type { Warning, WarningAnswer, WarningListOutput } from "../types";
import {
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
          <Empty title="Nothing to answer">Bowerbird asks here when it needs a person to decide.</Empty>
        ) : (
          <ul className="warnings">
            {loaded.value.items.map((warning) => (
              <WarningItem key={warning.id} warning={warning} />
            ))}
          </ul>
        ))}
      {loaded.status === "ready" && (
        <Pager path="/warnings" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />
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
          {WARNING_KIND_LABEL[warning.kind]}{" "}
          {!compact &&
            (title ? (
              <Link to={warning.want_id ? `/wants/${warning.want_id}` : `/titles/${title.id}`}>
                {title.name}
                {title.year != null && ` (${title.year})`}
              </Link>
            ) : (
              <Link to="/disk">{warning.root_id}</Link>
            ))}
          {episodes && <span className="muted"> {episodes}</span>}
        </h2>
        <span className="muted">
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
          It closes by itself once a scan of the place succeeds: <Link to="/disk">On disk</Link> says what to do.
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
