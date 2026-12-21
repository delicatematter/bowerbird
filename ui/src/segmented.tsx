import { createContext, useContext, type ReactNode } from "react";

const Radio = createContext(false);

/** One of a few views or filters, the chosen one filled. `radio` where exactly one is always chosen. */
export function Segmented(props: { label: string; className?: string; radio?: boolean; children: ReactNode }) {
  return (
    <div className={props.className ? `segmented ${props.className}` : "segmented"} role={props.radio ? "radiogroup" : "group"} aria-label={props.label}>
      <Radio.Provider value={!!props.radio}>{props.children}</Radio.Provider>
    </div>
  );
}

/** One button of a `Segmented`; `count` stands after its words. */
export function Segment(props: { on: boolean; onClick: () => void; disabled?: boolean; count?: ReactNode; children: ReactNode }) {
  const radio = useContext(Radio);
  return (
    <button
      type="button"
      role={radio ? "radio" : undefined}
      aria-checked={radio ? props.on : undefined}
      aria-pressed={radio ? undefined : props.on}
      className={props.on ? "on" : undefined}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      {props.children}
      {props.count !== undefined && <span className="figure tab-count">{props.count}</span>}
    </button>
  );
}
