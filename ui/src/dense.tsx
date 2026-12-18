// The dense layout (#2660), dense.css: a full-width page under the top menu with no Settings side list, its bars on
// top, one list that scrolls both ways and a footer always in view. The Organizer uses it, and the Tuner (#2658).
import { useEffect, useState, type CSSProperties, type ReactNode, type RefObject } from "react";

/** Heights in px, as dense.css sets them. */
export const DENSE_ROW = 18;
export const DENSE_HEAD = 28;

/** A column of a dense list: its width in CSS, and whether it stays in place as the list scrolls sideways. */
export type DenseColumn = { width: string; pinned?: boolean };

/** The row grid: its columns, and the width below which the list scrolls sideways. */
export function denseGrid(columns: DenseColumn[]): CSSProperties {
  const fixed = columns.reduce((sum, column) => sum + (parseInt(column.width, 10) || 0), 0);
  return {
    "--dense-cols": columns.map((column) => column.width).join(" "),
    "--dense-width": `${fixed}px`,
  } as CSSProperties;
}

/** Where pinned column `index` sits: the widths of the pinned columns before it. */
export function pinnedLeft(columns: DenseColumn[], index: number): CSSProperties {
  const left = columns.slice(0, index).reduce((sum, column) => sum + (column.pinned ? parseInt(column.width, 10) || 0 : 0), 0);
  return { "--dense-left": `${left}px` } as CSSProperties;
}

export function DenseLayout(props: { label: string; bars: ReactNode; foot: ReactNode; children: ReactNode }) {
  return (
    <section className="dense" aria-label={props.label}>
      {props.bars}
      {props.children}
      <footer className="dense-foot">{props.foot}</footer>
    </section>
  );
}

/** The rows of `count` that the scroll box shows, with `spare` more each way, redrawn as it scrolls or resizes. */
export function useShownRows(box: RefObject<HTMLElement | null>, count: number, rowHeight: number, spare = 12): [number, number] {
  const [view, setView] = useState({ top: 0, height: 900 });
  useEffect(() => {
    const element = box.current;
    if (!element) return;
    let frame = 0;
    const read = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setView({ top: element.scrollTop, height: element.clientHeight || 900 }));
    };
    read();
    element.addEventListener("scroll", read, { passive: true });
    window.addEventListener("resize", read);
    return () => {
      cancelAnimationFrame(frame);
      element.removeEventListener("scroll", read);
      window.removeEventListener("resize", read);
    };
  }, [box]);
  const first = Math.max(0, Math.floor(view.top / rowHeight) - spare);
  const last = Math.min(count, Math.ceil((view.top + view.height) / rowHeight) + spare);
  return [first, last];
}
