// Activity > Cleanup: what automations marked, with its approval and Keep, and what was deleted.
import type { ReactNode } from "react";
import { call } from "../api";
import { ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { Empty, ErrorBox, KindMark, Loading, useLoad } from "../common";
import { type LiveMessage, useNow } from "../live";
import { Help } from "../help";
import { FilterBar, MoreOnScroll, useListMenu, usePagedList } from "../paged-list";
import { Link } from "../router";
import { TableRow } from "../table-row";
import type { CleanupListOutput, EventListOutput, LimitUsed, LoggedEvent, Pending, Title } from "../types";
import { useKeep } from "../use-keep";
import { approvalWords, cleanupName, cleanedUpWhy, dateLabel, daysLabel, deletionWords, KEPT_FROM_CLEANUP, notDeletedWords, seasonLabel, sizeLabel, timeLabel } from "../words";

const CHANGES: LoggedEvent["name"][] = ["title.placed", "title.removed", "title.match_updated", "season.deleted", "media_path.scanned", "config.updated"];

const cleanupChanged = (change: LiveMessage) =>
  (change.kind === "nudge" && change.nudge.name === "cleanup") || (change.kind === "event" && (/\.(cleanup_\w+|cleaned_up|kept)$/.test(change.event.name) || CHANGES.includes(change.event.name)));

/** How many Titles have a mark nobody approved yet. */
export function useCleanupWaiting(): number {
  const list = useLoad("cleanup_list:waiting", () => call<CleanupListOutput>("cleanup_list", { limit: 1 }), cleanupChanged);
  return list.status === "ready" ? list.value.waiting : 0;
}

/** Its mark first, then the name; the state holds the longest wait, the last the two buttons. */
const COLUMNS: Columns = { name: "cleanup", widths: [null, "110px", "140px", "180px", "clamp(180px, 31vw, 480px)", "178px"] };

/** Title, size, when and why; its columns start where Pending's do. */
const DONE_COLUMNS: Columns = { name: "cleaned-up", widths: [null, "110px", "140px", "calc(180px + clamp(180px, 31vw, 480px) + 178px)"] };

type CleanedUp = Extract<LoggedEvent, { name: "title.cleaned_up" | "season.cleaned_up" }>;

const DONE: CleanedUp["name"][] = ["title.cleaned_up", "season.cleaned_up"];

const isDone = (event: LoggedEvent): event is CleanedUp => (DONE as string[]).includes(event.name);

export function Cleanup() {
  const [shown, menu] = useListMenu("Cleanup", [
    { label: "Pending", value: "pending" },
    { label: "Cleaned up", value: "done" },
  ]);
  return shown === "pending" ? <PendingList menu={menu} /> : <DoneList menu={menu} />;
}

function PendingList({ menu }: { menu: ReactNode }) {
  const { items, last, error, scroll } = usePagedList<Pending, CleanupListOutput>({
    key: "cleanup",
    read: (offset, limit) => call<CleanupListOutput>("cleanup_list", { offset, limit }),
    rereadOn: cleanupChanged,
    idOf: ({ title, season }) => `${title.id} ${season ?? ""}`,
    page: 40,
  });
  return (
    <>
      <FilterBar>
        {menu}
        <Help tip="cleanup.pending" about="Pending" />
      </FilterBar>
      {!items && (error ? <ErrorBox error={error} /> : <Loading />)}
      {items?.length === 0 && <Empty title="Nothing marked for cleanup" />}
      {items && items.length > 0 && (
        <ColumnTable columns={COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Title</th>
              <th>Size</th>
              <Th tip="cleanup.added">Added</Th>
              <th>Marked for cleanup</th>
              <Th tip="cleanup.keep">Deletion</Th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {items.map((one) => (
              <Row key={`${one.title.id} ${one.season ?? ""}`} one={one} limit={last?.limit ?? null} />
            ))}
          </tbody>
        </ColumnTable>
      )}
      <MoreOnScroll list={scroll} />
    </>
  );
}

function DoneList({ menu }: { menu: ReactNode }) {
  const { items, error, scroll } = usePagedList<LoggedEvent, EventListOutput>({
    key: "cleaned-up",
    read: (offset, limit) => call<EventListOutput>("event_list", { names: DONE, offset, limit }),
    rereadOn: (change) => change.kind === "event" && isDone(change.event),
    idOf: ({ id }) => id,
    page: 40,
  });
  // One whose every file stayed deleted nothing.
  const cleaned = items?.filter(isDone).filter(({ files }) => files.length > 0) ?? [];
  return (
    <>
      <FilterBar>
        {menu}
        <Help tip="cleanup.done" about="Cleaned up" />
      </FilterBar>
      {!items && (error ? <ErrorBox error={error} /> : <Loading />)}
      {items && cleaned.length === 0 && scroll.left === 0 && <Empty title="Nothing cleaned up" />}
      {cleaned.length > 0 && (
        <ColumnTable columns={DONE_COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Title</th>
              <th>Size</th>
              <th>Deleted</th>
              <th>Reason</th>
            </TableRow>
          </thead>
          <tbody>
            {cleaned.map((event) => (
              <DoneRow key={event.id} event={event} />
            ))}
          </tbody>
        </ColumnTable>
      )}
      <MoreOnScroll list={scroll} />
    </>
  );
}

/** The film, or the show and season, of a row. */
function Of({ title, season }: { title: Title; season: number | null }) {
  return (
    <span className="event-title">
      <KindMark kind={title.kind} />
      <span>
        <Link to={`/titles/${title.id}`}>{title.name}</Link>
        {title.year != null && <span className="tone-info"> ({title.year})</span>}
        {season !== null && ` ${seasonLabel(season)}`}
      </span>
    </span>
  );
}

function DoneRow({ event }: { event: CleanedUp }) {
  const now = useNow();
  return (
    <TableRow rowStyle="plain" opens>
      <td>
        <Of title={event.title} season={event.name === "season.cleaned_up" ? event.season : null} />
      </td>
      <td data-label="Size">{sizeLabel(event.bytes)}</td>
      <td data-label="Deleted">
        <time dateTime={event.happened_at} title={timeLabel(event.happened_at)}>
          {daysLabel(event.happened_at, now)}
        </time>
      </td>
      <td data-label="Reason">{cleanedUpWhy(event)}</td>
    </TableRow>
  );
}

function Row({ one, limit }: { one: Pending; limit: LimitUsed | null }) {
  const { title, season, bytes, added_at, marked_at, approved_at } = one;
  const name = cleanupName(title.name, season);
  const now = useNow();
  const keep = useKeep(title, season);
  return (
    <TableRow rowStyle="plain" opens>
      <td>
        <Of title={title} season={season} />
      </td>
      {/* In the room of the four, or of three beside a note, so the row keeps its height (rule 34). */}
      {keep.refused ? (
        <td colSpan={one.not_deleted ? 3 : 4} className="tone-error" role="alert">
          {keep.refused}
        </td>
      ) : (
        <>
          <td data-label="Size">{sizeLabel(bytes)}</td>
          <td data-label="Added">{dateLabel(added_at)}</td>
          <td data-label="Marked for cleanup">
            {marked_at && (
              <time dateTime={marked_at} title={timeLabel(marked_at)}>
                {daysLabel(marked_at, now)}
              </time>
            )}
          </td>
        </>
      )}
      {(!keep.refused || one.not_deleted) && (
        <td data-label="Deletion">
          {one.keep ? <span className="tone-info">{KEPT_FROM_CLEANUP}</span> : deletionWords(one, now)}
          {one.not_deleted && <div className="cell-note">{notDeletedWords(one.not_deleted, limit)}</div>}
        </td>
      )}
      <td className="row-actions">
        {!approved_at && !one.keep && (
          <ButtonSecondary
            label={`Approve ${name}…`}
            confirm={{ title: `Approve ${name} for cleanup?`, text: approvalWords(one), action: "Approve", doing: "Approving…" }}
            onClick={() => call("cleanup_approve", { title_id: title.id, season })}
          >
            Approve…
          </ButtonSecondary>
        )}
        {!one.keep && <ButtonSecondary {...keep.button}>Keep</ButtonSecondary>}
      </td>
    </TableRow>
  );
}
