import { useRef, type ReactNode } from "react";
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

/** A section's heading, its action (`Add`) at the line's end. On a Settings page every block stands under one (rule 56). */
export function ListHead(props: { title: ReactNode; add?: ReactNode }) {
  return (
    <div className="list-head">
      <h2 className="section-title">{props.title}</h2>
      {props.add}
    </div>
  );
}

/** A settings group: its head above, its rows in one panel, their values at one x: beside the group's own widest key. */
export function SettingsGroup({
  title,
  add,
  className,
  children,
  ...box
}: { title: ReactNode; add?: ReactNode; className?: string; children: ReactNode } & { [data: `data-${string}`]: string | undefined }) {
  const rows = useRef<HTMLDivElement>(null);
  useKeyColumn(rows);
  return (
    <>
      {(title || add) && <ListHead title={title} add={add} />}
      <div ref={rows} className={className ? `panel settings-form ${className}` : "panel settings-form"} {...box}>
        {children}
      </div>
    </>
  );
}
