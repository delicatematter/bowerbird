/** What the server says before a running download is stopped past its Tracker's share: each line once. */
export function HitAndRuns({ lines }: { lines: string[] }) {
  return [...new Set(lines)].map((line) => (
    <p key={line} className="tone-error">
      {line}
    </p>
  ));
}
