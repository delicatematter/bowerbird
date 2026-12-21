import type { ReactNode } from "react";

const drawn = (node: ReactNode) => node != null && node !== false && node !== "";

/** Every page's head, one layout (#2007): heading, one summary value, actions at the line's end, tabs below. */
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

/** A list's heading, its `Add <thing>` at the line's end; untitled where the page's heading names the list. */
export function ListHead(props: { title?: ReactNode; add?: ReactNode }) {
  return (
    <div className="list-head">
      {drawn(props.title) && <h2 className="section-title">{props.title}</h2>}
      {props.add}
    </div>
  );
}

/** A settings group: its head above, its rows in one panel, as Connections and the Tuner draw them. */
export function SettingsGroup({
  title,
  add,
  className,
  children,
  ...box
}: { title: ReactNode; add?: ReactNode; className?: string; children: ReactNode } & { [data: `data-${string}`]: string | undefined }) {
  return (
    <>
      <ListHead title={title} add={add} />
      <div className={className ? `panel settings-form ${className}` : "panel settings-form"} {...box}>
        {children}
      </div>
    </>
  );
}
