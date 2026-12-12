import { useState } from "react";
import { call, type OperationError } from "../api";
import { Empty, ErrorBox, Loading, announceChange, toOperationError, useChanged, useLoad } from "../common";
import { Link } from "../router";
import type { Warning, WarningListOutput } from "../types";
import { WARNING_ANSWER_LABEL, WARNING_KIND_LABEL, episodesLabel, partNumbers, timeLabel } from "../words";

export function Warnings() {
  const changed = useChanged();
  const loaded = useLoad(() => call<WarningListOutput>("warning_list"), [changed]);
  return (
    <section>
      <div className="page-head">
        <h1>Warnings</h1>
        {loaded.status === "ready" && <span className="count">{loaded.value.warnings.length} to answer</span>}
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.warnings.length === 0 ? (
          <Empty title="Nothing to answer">Bowerbird asks here when it needs a person to decide.</Empty>
        ) : (
          <ul className="warnings">
            {loaded.value.warnings.map((warning) => (
              <WarningItem key={warning.id} warning={warning} />
            ))}
          </ul>
        ))}
    </section>
  );
}

/** One Warning and its answers; answering announces the change, so lists and the header reread. */
export function WarningItem({ warning, compact }: { warning: Warning; compact?: boolean }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const answer = (choice: Warning["answers"][number]) => {
    setBusy(true);
    setError(undefined);
    call("warning_answer", { warning_id: warning.id, answer: choice })
      .then(() => announceChange())
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  const { title } = warning;
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <li className="panel warning">
      <div className="panel-head">
        <h2>
          {WARNING_KIND_LABEL[warning.kind]}{" "}
          {!compact && (
            <Link to={warning.want_id ? `/wants/${warning.want_id}` : `/titles/${title.id}`}>
              {title.name}
              {title.year != null && ` (${title.year})`}
            </Link>
          )}
          {episodes && <span className="muted"> {episodes}</span>}
        </h2>
        <span className="muted">{timeLabel(warning.raised_at)}</span>
      </div>
      <p>{warning.message}</p>
      <div className="actions">
        {warning.answers.map((choice) => (
          <button
            key={choice}
            type="button"
            className={choice === "cancel" ? "danger" : "primary"}
            disabled={busy}
            onClick={() => answer(choice)}
          >
            {WARNING_ANSWER_LABEL[choice]}
          </button>
        ))}
        {warning.answers.includes("cancel") && (
          <span className="muted">Stopping cancels the Want; what is already in the library stays.</span>
        )}
      </div>
      {error && <ErrorBox error={error} />}
    </li>
  );
}
