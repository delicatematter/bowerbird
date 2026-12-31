// The one place a table row is drawn (docs/design-language.md, Row styles). design-check refuses a `<tr>` anywhere else.
import type { ComponentProps, MouseEvent } from "react";
import type { RowStyle } from "./row-styles";

/** What a click anywhere on a row does (rule 37): press the row's own link or chevron, or run a function where it has neither. */
type Opens = boolean | (() => void);

type Styled<Tag extends "tr" | "div"> = Omit<ComponentProps<Tag>, "className" | "style" | "onClick"> & { rowStyle: RowStyle; opens?: Opens };

const selected = () => getSelection()?.toString() ?? "";
/** The text selected when the mouse went down. */
let selectedBefore = "";

/** `opens` as the props of a row, or of a card in a list. */
export function rowClick(opens: Opens | undefined) {
  if (!opens) return {};
  return {
    "data-opens": typeof opens === "function" ? "itself" : "",
    onMouseDown: () => {
      selectedBefore = selected();
    },
    onClick: (event: MouseEvent<HTMLElement>) => {
      const { currentTarget: row, target } = event;
      // A dialog a row opened is outside it on the page, and its clicks still bubble here through React.
      if (!(target instanceof Element) || !row.contains(target)) return;
      // These keep their own click; `.compare-opened` is what a Compare row opened to.
      const own = target.closest("a, button, input, select, textarea, label, summary, [role=dialog], .compare-opened");
      // One around the row, such as the dialog its table is in, takes nothing from it.
      if (own && row.contains(own)) return;
      // The end of a drag that selected text, such as a Release's name to copy. Text selected before the press blocks nothing.
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (selected() && selected() !== selectedBefore) return;
      if (typeof opens === "function") opens();
      else row.querySelector<HTMLElement>("a[href], button[aria-expanded]")?.click();
    },
  };
}

/** A row of a `<table>`. It takes no class of its own: a new look is a new row style. */
export function TableRow({ rowStyle, opens, ...rest }: Styled<"tr">) {
  // After `rest`, so a spread cannot bring a class or a style in.
  return <tr {...rest} {...rowClick(opens)} className={rowStyle} style={undefined} />;
}

/** A row of the Organizer or the Compare list, which are grids in the table's look; `layout` is where it sits, never a color. */
export function GridRow({ rowStyle, opens, grid, layout, ...rest }: Styled<"div"> & { grid: "organizer-row" | "compare-row"; layout?: ComponentProps<"div">["style"] }) {
  return <div {...rest} {...rowClick(opens)} className={`${grid} ${rowStyle}`} style={layout} />;
}
