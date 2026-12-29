// Activity > Cleanup: what Automations marked, with its approval and Keep.
import { call } from "../api";
import { ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { Empty, ErrorBox, KindMark, Loading, useLoad } from "../common";
import { type LiveMessage, useNow } from "../live";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import { TableRow } from "../table-row";
import type { CleanupListOutput, LoggedEvent, Pending } from "../types";
import { useKeep } from "../use-keep";
import { cleanupName, dateLabel, daysLabel, deletionWords, seasonLabel, sizeLabel, timeLabel } from "../words";

const CHANGES: LoggedEvent["name"][] = ["title.placed", "title.removed", "title.match_updated", "season.deleted", "media_path.scanned", "config.updated"];

const cleanupChanged = ({ kind, ...change }: LiveMessage) => kind === "event" && "event" in change && (/\.(cleanup_\w+|kept)$/.test(change.event.name) || CHANGES.includes(change.event.name));

/** How many Titles have a mark nobody approved yet. */
export function useCleanupWaiting(): number {
  const list = useLoad("cleanup_list:waiting", () => call<CleanupListOutput>("cleanup_list", { limit: 1 }), cleanupChanged);
  return list.status === "ready" ? list.value.waiting : 0;
}

/** Its mark first, then the name; the state holds the longest wait, the last the two buttons. */
const COLUMNS: Columns = { name: "cleanup", widths: [null, "110px", "140px", "180px", "clamp(180px, 19vw, 290px)", "178px"] };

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
      <ListHead
        title={
          <>
            Pending <Help tip="cleanup.pending" about="Pending" />
          </>
        }
      />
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
  const now = useNow();
  const keep = useKeep(title, season);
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
      {keep.refused ? (
        <td colSpan={4} className="tone-error" role="alert">
          {keep.refused}
        </td>
      ) : (
        <>
          <td data-label="Size">{sizeLabel(bytes)}</td>
          <td data-label="Added">{dateLabel(added_at)}</td>
          <td data-label="Marked for cleanup">
            <time dateTime={marked_at} title={timeLabel(marked_at)}>
              {daysLabel(marked_at, now)}
            </time>
          </td>
          <td data-label="Deletion">
            {deletionWords(one, now)}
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
        <ButtonSecondary {...keep.button}>Keep</ButtonSecondary>
      </td>
    </TableRow>
  );
}
