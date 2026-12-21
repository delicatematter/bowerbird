import { useEffect, useState } from "react";
import { Link } from "./router";

export type BannerLine = { key: string; text: string; to: string; fix: string };

/** One row per place: of lines that send to the same page, the first, the most blocking, stays. */
function byPlace(lines: BannerLine[]): BannerLine[] {
  return lines.filter((line, at) => lines.findIndex((other) => other.to === line.to) === at);
}

/**
 * What keeps Bowerbird from its work, one sentence a row, each linked to where it is fixed (rule 26).
 * `lines` is undefined while loading. With `page`, the banner keeps as many rows as it opened the page
 * with: a row raised meanwhile waits for the next page, so the page never moves down under the reader.
 */
export function Banner({ lines, label, page }: { lines?: BannerLine[]; label: string; page?: string }) {
  const rows = lines && byPlace(lines);
  const [room, setRoom] = useState<{ page: string; rows: number }>();
  const opened = room && room.page === page ? room.rows : undefined;
  const count = rows?.length;
  useEffect(() => {
    if (count !== undefined && page !== undefined && opened === undefined) setRoom({ page, rows: count });
  }, [count, page, opened]);
  const shown = opened === undefined ? rows : rows?.slice(0, opened);
  if (!shown || shown.length === 0) return null;
  return (
    <ul className="hard-errors" aria-label={label}>
      {shown.map((line) => (
        <li key={line.key} className="hard-error" role="alert">
          <span>{line.text}</span>
          <Link to={line.to}>{line.fix}</Link>
        </li>
      ))}
    </ul>
  );
}
