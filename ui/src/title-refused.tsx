// The Releases refused for a Title's Want, and Forget, which lets one be taken again.
import { useState } from "react";
import { call } from "./api";
import { ErrorBox, ReleaseName, StatePill, When, announceChange, toOperationError, useLoad } from "./common";
import { FileCompared } from "./comparison";
import { Confirm, useConfirm } from "./confirm";
import { TableRow } from "./table-row";
import { searchedNothing } from "./title-head";
import type { OperationError, Part, Refusal, TitleClearRefusalsOutput, TitleListRefusalsOutput, Title, Want } from "./types";
import { offers } from "./want-actions";
import { capitalized, episodesLabel, partNumbers, reasonWords } from "./words";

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
export function Refused({ title, parts, want }: { title: Title; parts: Part[]; want: Want }) {
  const titleId = title.id;
  const [busy, setBusy] = useState(false);
  const confirm = useConfirm();
  const [error, setError] = useState<OperationError>();
  /** Why the search after a Forget started nothing. */
  const [nothing, setNothing] = useState<string>();
  const ids = parts.map((part) => part.id).join(",");
  const loaded = useLoad(
    `title_list_refusals:${titleId}:${ids}`,
    () => (ids ? call<TitleListRefusalsOutput>("title_list_refusals", { title_id: titleId }) : Promise.resolve({ refusals: [], seeding: [] })),
    (change) =>
      (change.kind === "event" && ["release_refused", "refusal_cleared", "download_replaced"].includes(change.event.name)) ||
      (change.kind === "nudge" && change.nudge.name === "job"),
  );
  const refusals: Refusal[] = loaded.status === "ready" ? loaded.value.refusals : [];
  const seeding = loaded.status === "ready" ? loaded.value.seeding : [];
  const mine = refusals.filter((refusal) => parts.some((part) => part.id === refusal.part_id));
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const unsearched = (
    <span className="tone-info" role="status">
      {nothing}
    </span>
  );
  // The last one forgotten takes the table with it, not the answer.
  if (mine.length === 0)
    return nothing ? (
      <section className="panel">
        <h2>Refused</h2>
        {unsearched}
      </section>
    ) : null;
  const rows = byRelease(mine);
  const forgets = offers(want.state, "forget");
  const episodes = parts.some((part) => part.season != null);
  // The joiner keeps a range on one line.
  const label = (row: Refusal[]) =>
    episodesLabel(partNumbers(parts.filter((part) => row.some((refusal) => refusal.part_id === part.id)))).replaceAll("–", "–\u2060");

  const forget = async (row?: Refusal[]) => {
    setBusy(true);
    setError(undefined);
    setNothing(undefined);
    const refusal_ids = (row ?? mine).map((refusal) => refusal.id);
    try {
      setNothing(searchedNothing(await call<TitleClearRefusalsOutput>("title_clear_refusals", { title_id: titleId, refusal_ids })));
    } catch (e: unknown) {
      setError(toOperationError(e));
    } finally {
      announceChange();
      setBusy(false);
      confirm.done();
    }
  };

  return (
    <section className="panel">
      <h2>Refused</h2>
      <table className="stack">
        <thead>
          <TableRow rowStyle="head">
            {episodes && <th>Episode</th>}
            <th>Release</th>
            <th>
              <span className="nowrap">What happened</span>
            </th>
            <th>When</th>
            {forgets && <th aria-label="Forget and search" />}
          </TableRow>
        </thead>
        <tbody>
          {rows.map((row) => (
            <TableRow rowStyle="plain" key={row[0].release_name.toLowerCase()}>
              {episodes && <td data-label="Episode">{label(row)}</td>}
              <td data-label="Release">
                <ReleaseName name={row[0].release_name} />
                {row.some(({ client_download_id: id }) => id && seeding.includes(id)) && (
                  <StatePill state="seeding" />
                )}
              </td>
              <td data-label="What happened">{row[0].compared ? <FileCompared compared={row[0].compared} line={row[0].reason} /> : capitalized(reasonWords(row[0].reason))}</td>
              <td data-label="When" className="when">
                <When at={row[0].refused_at} />
              </td>
              {forgets && (
                <td>
                  <button type="button" disabled={busy} onClick={() => void forget(row)}>
                    Forget and search
                  </button>
                </td>
              )}
            </TableRow>
          ))}
        </tbody>
      </table>
      {forgets && (
        <div className="refused-foot">
          {confirm.asking ? (
            <Confirm as="span" action={`Forget ${rows.length} and search`} busy={busy} onConfirm={() => void forget()} onBack={confirm.back} />
          ) : (
            <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
              Forget and search again…
            </button>
          )}
          {unsearched}
        </div>
      )}
      {error && <ErrorBox error={error} />}
    </section>
  );
}
