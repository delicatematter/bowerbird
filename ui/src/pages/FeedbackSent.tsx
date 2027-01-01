// Settings > Metadata: every report an agent sent about Bowerbird, whole.
import { Fragment } from "react";
import { call } from "../api";
import { ColumnTable, Th, type Columns, WHEN_WIDTH } from "../columns";
import { Empty, ErrorBox, KindTag, Loading, StatePill, When } from "../common";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { TableRow } from "../table-row";
import type { FeedbackListOutput, FeedbackSent as Report } from "../types";

const PAGE = 50;

const COLUMNS: Columns = { name: "feedback", widths: [WHEN_WIDTH, "90px", "180px", null], narrow: ["120px", "80px", "120px", null] };
const STATED_COLUMNS: Columns = { name: "feedback-stated", widths: [WHEN_WIDTH, "160px", "90px", "180px", null], narrow: ["120px", "150px", "80px", "120px", null] };

/** The texts of a report, in the order they are filled in. */
const TEXTS = [
  ["Doing", "doing"],
  ["Happened", "happened"],
  ["Expected", "expected"],
  ["Feedback", "feedback"],
] as const;

export const useFeedbackSent = () =>
  usePagedList<Report, FeedbackListOutput>({
    key: "feedback_list",
    page: PAGE,
    read: (offset, limit) => call<FeedbackListOutput>("feedback_list", { offset, limit }),
    rereadOn: (change) => change.kind === "nudge" && change.nudge.name === "feedback",
    idOf: (report) => report.id,
  });

export function FeedbackSent({ list }: { list: ReturnType<typeof useFeedbackSent> }) {
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  if (list.items.length === 0) return <Empty title="No reports sent" />;
  const stated = list.items.some((report) => report.unconfirmed);
  return (
    <>
      <div className="table-scroll">
        <ColumnTable columns={stated ? STATED_COLUMNS : COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Sent</th>
              {stated && <Th tip="column.report_state">State</Th>}
              <th>Kind</th>
              <th>About</th>
              <th>Report</th>
            </TableRow>
          </thead>
          <tbody>
            {list.items.map((report) => (
              <TableRow rowStyle="plain" key={report.id}>
                <td data-label="Sent">
                  <When at={report.sent_at} />
                </td>
                {stated && <td data-label="State"><StatePill state={report.unconfirmed ? "unconfirmed" : "received"} /></td>}
                <td data-label="Kind">{report.kind && <KindTag kind={report.kind} />}</td>
                <td data-label="About">{report.about}</td>
                <td>
                  <dl className="facts">
                    {TEXTS.map(([label, key]) =>
                      report[key] ? (
                        <Fragment key={key}>
                          <dt>{label}</dt>
                          <dd>{report[key]}</dd>
                        </Fragment>
                      ) : null,
                    )}
                  </dl>
                </td>
              </TableRow>
            ))}
          </tbody>
        </ColumnTable>
      </div>
      <MoreOnScroll list={list.scroll} />
    </>
  );
}
