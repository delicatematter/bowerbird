import type { FreeText } from "./free-text";

/** What the server says before a running download is stopped past its Tracker's share: each line once. */
export function HitAndRuns({ lines }: { lines: FreeText[] }) {
  return [...new Set(lines)].map((line, index) => (
    <p key={index} className="tone-error">
      {line}
    </p>
  ));
}
