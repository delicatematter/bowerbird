// Activity > Cleanup: what Automations marked, with its approval and Keep.
import { useState } from "react";
import { call } from "../api";
import { ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { Empty, ErrorBox, KindMark, Loading, toOperationError, useLoad } from "../common";
import { type LiveMessage, useNow } from "../live";
import { ListHead } from "../page-head";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import { TableRow } from "../table-row";
import type { CleanupListOutput, LoggedEvent, Pending } from "../types";
import { cleanupName, dateLabel, daysLabel, seasonLabel, shownError, sizeLabel, timeLabel } from "../words";

const CHANGES: LoggedEvent["name"][] = ["title.placed", "title.removed", "title.match_updated", "season.deleted", "media_path.scanned", "config.updated"];

const cleanupChanged = ({ kind, ...change }: LiveMessage) => kind === "event" && "event" in change && (/\.(cleanup_\w+|kept|keep_removed)$/.test(change.event.name) || CHANGES.includes(change.event.name));

/** How many marks nobody approved yet. */
export function useCleanupWaiting(): number {
  const list = useLoad("cleanup_list:waiting", () => call<CleanupListOutput>("cleanup_list", { limit: 1 }), cleanupChanged);
  return list.status === "ready" ? list.value.waiting : 0;
}

/** Its mark first, then the name; the state holds the longest wait, the last the two buttons. */
const COLUMNS: Columns = { name: "cleanup", widths: [null, "110px", "150px", "150px", "clamp(180px, 17vw, 260px)", "178px"] };

export function Cleanup() {
  const list = usePagedList<Pending, CleanupListOutput>({
    key: "cleanup",
    read: (offset, limit) => call<CleanupListOutput>("cleanup_list", { offset, limit }),
    rereadOn: cleanupChanged,
    idOf: ({ title, season }) => `${title.id} ${season ?? ""}`,
    page: 40,
  });
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  if (list.items.length === 0) return <Empty title="Nothing marked for cleanup" />;
  return (
    <>
      <ListHead title="Pending" />
      <ColumnTable columns={COLUMNS} className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>Size</th>
            <Th tip="cleanup.added">Added</Th>
            <th>Marked</th>
            <th>Approval</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {list.items.map((one) => (
            <Row key={`${one.title.id} ${one.season ?? ""}`} one={one} />
          ))}
        </tbody>
      </ColumnTable>
      <MoreOnScroll list={list.scroll} />
    </>
  );
}

function Row({ one }: { one: Pending }) {
  const { title, season, bytes, added_at, marked_at, approved_at } = one;
  const name = cleanupName(title.name, season);
  const [refused, setRefused] = useState<string>();
  const keep = async () => {
    try {
      await call("title_update", { title_id: title.id, ...(season === null ? { keep: true } : { seasons_kept: [season] }) });
      setRefused(undefined);
    } catch (error) {
      setRefused(shownError(toOperationError(error).message));
    }
    return undefined;
  };
  return (
    <TableRow rowStyle="plain" opens>
      <td>
        <span className="event-title">
          <KindMark kind={title.kind} />
          <span>
            <Link to={`/titles/${title.id}`}>{title.name}</Link>
            {title.year != null && <span className="tone-info"> ({title.year})</span>}
            {season !== null && ` ${seasonLabel(season)}`}
          </span>
        </span>
      </td>
      {/* In the room of the four, so the row keeps its height (rule 34). */}
      {refused ? (
        <td colSpan={4} className="tone-error" role="alert">
          {refused}
        </td>
      ) : (
        <>
          <td data-label="Size">{sizeLabel(bytes)}</td>
          <td data-label="Added">{dateLabel(added_at)}</td>
          <td data-label="Marked">
            <Days at={marked_at} />
          </td>
          <td data-label="Approval" className={approved_at ? "tone-info" : undefined}>
            <Approval one={one} />
          </td>
        </>
      )}
      <td className="row-actions">
        {!approved_at && (
          <ButtonSecondary
            label={`Approve ${name}…`}
            confirm={{ title: `Approve ${name} for cleanup?`, text: `Its files, ${sizeLabel(bytes)}, are deleted permanently when room is needed`, action: "Approve", doing: "Approving…" }}
            onClick={() => call("cleanup_approve", { title_id: title.id, season })}
          >
            Approve…
          </ButtonSecondary>
        )}
        <ButtonSecondary label={`Keep ${name}`} ask={keep}>
          Keep
        </ButtonSecondary>
      </td>
    </TableRow>
  );
}

function Approval({ one: { approved_at, approves_at } }: { one: Pending }) {
  if (approved_at) return <>Approved <Days at={approved_at} /></>;
  return approves_at ? <>By itself <Days at={approves_at} due /></> : "Waits for you";
}

function Days({ at, due }: { at: string; due?: boolean }) {
  return (
    <time dateTime={at} title={timeLabel(at)}>
      {daysLabel(at, useNow(), due)}
    </time>
  );
}
