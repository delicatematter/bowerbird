// The one place a table row is drawn (docs/design-language.md, Row styles). design-check refuses a `<tr>` anywhere else.
import type { ComponentProps } from "react";
import type { RowStyle } from "./row-styles";

type Styled<Tag extends "tr" | "div"> = Omit<ComponentProps<Tag>, "className" | "style"> & { rowStyle: RowStyle };

/** A row of a `<table>`. It takes no class of its own: a new look is a new row style. */
export function TableRow({ rowStyle, ...rest }: Styled<"tr">) {
  // After `rest`, so a spread cannot bring a class or a style in.
  return <tr {...rest} className={rowStyle} style={undefined} />;
}

/** A row of the Organizer or the Compare list, which are grids in the table's look; `layout` is where it sits, never a color. */
export function GridRow({ rowStyle, grid, layout, ...rest }: Styled<"div"> & { grid: "organizer-row" | "compare-row"; layout?: ComponentProps<"div">["style"] }) {
  return <div {...rest} className={`${grid} ${rowStyle}`} style={layout} />;
}
