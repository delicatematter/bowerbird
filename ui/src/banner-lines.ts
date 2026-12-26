// Kept apart from banner.tsx and hard-errors.tsx so node --test can import it without JSX.
import type { InvalidItem } from "./types";

/** `own`: its row always stays, such as a Config file's, which no other line says. */
export type BannerLine = { key: string; text: string; to: string; fix: string; own?: boolean };

/** One row per place: of lines that send to the same page, the first, the most blocking, stays. */
export function byPlace(lines: BannerLine[]): BannerLine[] {
  return lines.filter((line, at) => line.own || lines.findIndex((other) => !other.own && other.to === line.to) === at);
}

const TRACKERS = { to: "/settings/trackers", fix: "Trackers" };
const CONNECTIONS = { to: "/settings/connections", fix: "Connections" };

/** Where each Config kind's items are listed. */
const PLACE: Record<string, { to: string; fix: string }> = {
  library: { to: "/settings/storage", fix: "Media paths" },
  profile: { to: "/settings/tuner", fix: "Tuner" },
  tracker: TRACKERS,
  adapter: { to: "/settings/trackers#adapters", fix: "Adapters" },
  jellyfin_sink: CONNECTIONS,
  plex_server: CONNECTIONS,
  list: CONNECTIONS,
};

/** A Config file that does not load: its name, then why, its first reason in full and how many more. */
export function invalidItemLine({ kind, file, errors }: InvalidItem): BannerLine {
  const [first, ...more] = errors;
  // A field's message says what it takes, such as "a list", or what is wrong, such as "taken".
  const why = first.field ? `check ${first.field} (${first.message})` : first.message;
  const text = `${file} does not load, so it is not used: ${why}${more.length > 0 ? `, and ${more.length} more` : ""}`;
  return { key: file, text, ...(PLACE[kind] ?? { to: "/settings/advanced", fix: "Settings" }), own: true };
}
