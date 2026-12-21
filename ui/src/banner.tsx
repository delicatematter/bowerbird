import { Link } from "./router";

export type BannerLine = { key: string; text: string; to: string; fix: string };

/** What keeps Bowerbird from its work, one sentence a line, each linked to where it is fixed (rule 26). */
export function Banner({ lines, label }: { lines: BannerLine[]; label: string }) {
  if (lines.length === 0) return null;
  return (
    <ul className="hard-errors" aria-label={label}>
      {lines.map((line) => (
        <li key={line.key} className="hard-error" role="alert">
          <span>{line.text}</span>
          <Link to={line.to}>{line.fix}</Link>
        </li>
      ))}
    </ul>
  );
}
