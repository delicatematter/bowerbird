// #2567: the hosted relay counts installs, per UTC day and per version, in its Durable Object's
// storage, which survives the container's sleep and a deploy. Only the current day's ids are kept,
// to count them distinct; a past day keeps its counts alone. No path is stored beside an id.

/** Bowerbird sends both on every call to a relay (`bowerbird-http`'s `VERSION_HEADER` and `INSTALL_HEADER`). */
export const VERSION_HEADER = "bowerbird-version";
export const INSTALL_HEADER = "bowerbird-install";

/** The part of a Durable Object's `ctx.storage.sql` used here. */
export type Sql = { exec(query: string, ...bindings: (string | number)[]): { toArray(): Record<string, unknown>[] } };

const ID = /^[A-Za-z0-9_-]{1,64}$/;
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}(-[0-9A-Za-z.-]{1,32})?$/;

export function prepare(sql: Sql): void {
  sql.exec("CREATE TABLE IF NOT EXISTS seen (day TEXT NOT NULL, id TEXT NOT NULL, version TEXT NOT NULL, PRIMARY KEY (day, id, version))");
  sql.exec("CREATE TABLE IF NOT EXISTS days (day TEXT PRIMARY KEY, installs INTEGER NOT NULL)");
  sql.exec("CREATE TABLE IF NOT EXISTS versions (day TEXT NOT NULL, version TEXT NOT NULL, installs INTEGER NOT NULL, PRIMARY KEY (day, version))");
}

const dayOf = (now: number) => new Date(now).toISOString().slice(0, 10);

/** Turns each past day's ids into its counts, then forgets them. */
function close(sql: Sql, today: string): void {
  sql.exec("INSERT OR REPLACE INTO days SELECT day, count(DISTINCT id) FROM seen WHERE day < ? GROUP BY day", today);
  sql.exec("INSERT OR REPLACE INTO versions SELECT day, version, count(DISTINCT id) FROM seen WHERE day < ? GROUP BY day, version", today);
  sql.exec("DELETE FROM seen WHERE day < ?", today);
}

/** Counts the install a request names; one without both headers in shape is not counted. */
export function record(sql: Sql, headers: Headers, now: number): void {
  const id = headers.get(INSTALL_HEADER);
  const version = headers.get(VERSION_HEADER);
  if (id === null || version === null || !ID.test(id) || !VERSION.test(version)) return;
  const today = dayOf(now);
  close(sql, today);
  sql.exec("INSERT OR IGNORE INTO seen (day, id, version) VALUES (?, ?, ?)", today, id, version);
}

type Day = { day: string; installs: number; versions: Record<string, number> };

/** `/stats`: installs per day, newest first, and per version. No id. */
export function stats(sql: Sql, now: number): Response {
  const today = dayOf(now);
  close(sql, today);
  const days = new Map<string, Day>();
  const totals = sql.exec(
    "SELECT day, installs FROM days UNION ALL SELECT day, count(DISTINCT id) FROM seen GROUP BY day",
  );
  for (const row of totals.toArray()) days.set(String(row.day), { day: String(row.day), installs: Number(row.installs), versions: {} });
  const versions = sql.exec(
    "SELECT day, version, installs FROM versions UNION ALL SELECT day, version, count(DISTINCT id) FROM seen GROUP BY day, version",
  );
  for (const row of versions.toArray()) {
    const day = days.get(String(row.day));
    if (day) day.versions[String(row.version)] = Number(row.installs);
  }
  const body = JSON.stringify({ days: [...days.values()].sort((a, b) => b.day.localeCompare(a.day)) });
  return new Response(body, { headers: { "content-type": "application/json", "cache-control": "no-store" } });
}

/** `request` as the container gets it: the relay never sees an install's id. */
export function forwarded(request: Request, target: string): Request {
  const sent = new Request(target, request);
  sent.headers.delete(INSTALL_HEADER);
  return sent;
}
