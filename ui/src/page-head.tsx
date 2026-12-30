import { useRef, type ReactNode } from "react";
import { FieldKey, RequiredMark } from "./fields";
import { Help } from "./help";
import { useKeyColumn } from "./key-column";

const drawn = (node: ReactNode) => node != null && node !== false && node !== "";

/** Every page's head, one layout: heading, one summary value, actions at the line's end, tabs below. */
export function PageHead(props: { title: ReactNode; summary?: ReactNode; actions?: ReactNode; tabs?: ReactNode }) {
  return (
    <>
      <div className="page-head">
        <h1>{props.title}</h1>
        {drawn(props.summary) && <span className="head-summary">{props.summary}</span>}
        {drawn(props.actions) && <div className="head-actions">{props.actions}</div>}
      </div>
      {drawn(props.tabs) && <div className="head-tabs">{props.tabs}</div>}
    </>
  );
}

/** A section's heading, its action (`Add`) at the line's end. On a Settings page a block stands under one, unless it would repeat the page's title (rule 56). */
export function ListHead(props: { title?: ReactNode; add?: ReactNode }) {
  return (
    <div className="list-head">
      {drawn(props.title) && <h2 className="section-title">{props.title}</h2>}
      {props.add}
    </div>
  );
}

/** A settings group: its head above, its rows in one panel, their values at one x: beside the group's own widest key. */
export function SettingsGroup({
  title,
  add,
  widest,
  children,
  ...box
}: { title?: ReactNode; add?: ReactNode; /** For rows that come and go with a choice: the longest key of any, so none moves another. Each row takes a line. */ widest?: string; children: ReactNode } & { [data: `data-${string}`]: string | undefined }) {
  const rows = useRef<HTMLDivElement>(null);
  useKeyColumn(rows);
  return (
    <>
      {(title || add) && <ListHead title={title} add={add} />}
      <div ref={rows} className={widest ? "panel settings-form one-row-a-line" : "panel settings-form"} {...box}>
        {widest && (
          <div className="key-room" aria-hidden="true">
            <FieldKey name={widest}>
              <Help tip={widest} about={widest} />
              <RequiredMark when />
            </FieldKey>
          </div>
        )}
        {children}
      </div>
    </>
  );
}
