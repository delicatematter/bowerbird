// The hosted relay's stored answers, in the Durable Object's SQLite: they outlive the
// container's sleep. The container asks for them by the calls in `store-calls.json`, which its
// own side (`crates/bowerbird-relay/src/store/object.rs`) is tested against too. Also the edge
// copies still to purge: a feed's position moves on only once there are none.

type Value = string | number | null | ArrayBuffer;
/** The part of a Durable Object's `ctx.storage.sql` used here. */
export type Sql = { exec(query: string, ...bindings: Value[]): { toArray(): Record<string, Value>[] } };
export type Purge = (options: { tags: string[] } | { purgeEverything: true }) => Promise<{ success: boolean; errors?: unknown }>;

/** Cloudflare's limits: 100 tags a call, 5 calls a minute. */
export const TAGS_A_CALL = 100;
export const CALLS_A_ROUND = 5;
/** In `purges`, every edge copy there is. Sorts before any tag, which starts with `/`. */
const EVERYTHING = "*";

type Head = { key: string; tags: string[]; asked_at: number; expires_at: number; names?: string; seasons?: number[]; episodes?: number[]; size: number };

const NEWLINE = 10;

export class Answers {
  readonly #sql: Sql;

  constructor(sql: Sql) {
    this.#sql = sql;
    // One row written an answer: no index beside the key, and the daily pass skips over `body`,
    // which is last.
    sql.exec(
      "CREATE TABLE IF NOT EXISTS answers (key TEXT PRIMARY KEY, tags TEXT NOT NULL, asked_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, names TEXT, body BLOB NOT NULL) WITHOUT ROWID",
    );
    // Which shows a TheTVDB id is or was part of: one that moved must still end the show it left.
    // Kept when a show's answer goes, so building it again writes only what is new.
    for (const part of ["seasons", "episodes"]) sql.exec(`CREATE TABLE IF NOT EXISTS ${part} (id INTEGER NOT NULL, show TEXT NOT NULL, PRIMARY KEY (id, show)) WITHOUT ROWID`);
    sql.exec("CREATE TABLE IF NOT EXISTS purges (tag TEXT PRIMARY KEY) WITHOUT ROWID");
    // `next_*` waits for the purges.
    sql.exec("CREATE TABLE IF NOT EXISTS feeds (name TEXT PRIMARY KEY, through INTEGER, ran_at INTEGER, next_through INTEGER, next_ran_at INTEGER) WITHOUT ROWID");
  }

  /** One call of the container. */
  answer(path: string, body: ArrayBuffer): Response {
    const sent = () => JSON.parse(new TextDecoder().decode(body));
    let found: Uint8Array | string | null = null;
    switch (path) {
      case "/read":
        found = this.#read(sent());
        break;
      case "/write":
        if (!this.#write(new Uint8Array(body))) return new Response("not a whole row", { status: 400 });
        break;
      case "/drop":
        this.#drop(sent());
        break;
      case "/positions":
        found = JSON.stringify(this.#positions());
        break;
      case "/reached":
        this.#reached(sent());
        break;
      case "/shorten":
        this.#shorten(sent());
        break;
      case "/sweep":
        this.#sweep(sent());
        break;
      default:
        return new Response("unknown call", { status: 404 });
    }
    return new Response(found, { status: found === null ? 204 : 200 });
  }

  #read({ key, now }: { key: string; now: number }): Uint8Array | null {
    const [row] = this.#sql.exec("SELECT tags, asked_at, expires_at, names, body FROM answers WHERE key = ? AND expires_at > ?", key, now).toArray();
    if (!row) return null;
    const body = new Uint8Array(row.body as ArrayBuffer);
    const head: Head = {
      key,
      tags: JSON.parse(String(row.tags)),
      asked_at: Number(row.asked_at),
      expires_at: Number(row.expires_at),
      ...(row.names === null ? {} : { names: String(row.names) }),
      size: body.length,
    };
    const line = new TextEncoder().encode(`${JSON.stringify(head)}\n`);
    const whole = new Uint8Array(line.length + body.length);
    whole.set(line);
    whole.set(body, line.length);
    return whole;
  }

  #write(sent: Uint8Array): boolean {
    const end = sent.indexOf(NEWLINE);
    if (end < 0) return false;
    const { key, tags, asked_at, expires_at, names, seasons, episodes, size }: Head = JSON.parse(new TextDecoder().decode(sent.subarray(0, end)));
    const body = sent.slice(end + 1);
    if (body.length !== size) return false;
    this.#sql.exec(
      "INSERT OR REPLACE INTO answers (key, tags, asked_at, expires_at, names, body) VALUES (?, ?, ?, ?, ?, ?)",
      key,
      JSON.stringify(tags),
      asked_at,
      expires_at,
      names ?? null,
      body.buffer,
    );
    for (const [part, ids] of Object.entries({ seasons, episodes })) {
      if (!ids?.length) continue;
      this.#sql.exec(
        `INSERT OR IGNORE INTO ${part} (id, show) SELECT value, ? FROM json_each(?)`,
        key,
        JSON.stringify(ids),
      );
    }
    return true;
  }

  /** Each entry is a time by key or id: a row asked for at or after it holds the change. */
  #drop({ titles, seasons, episodes }: Record<"titles" | "seasons" | "episodes", Record<string, number>>): void {
    // CROSS JOIN keeps the order: what the feed names is looked up, never every row.
    const part = (name: string) =>
      `SELECT a.key FROM json_each(?) AS f CROSS JOIN ${name} AS p ON p.id = CAST(f.key AS INTEGER) CROSS JOIN answers AS a ON a.key = p.show WHERE a.asked_at < f.value`;
    const gone = this.#sql.exec(
      `DELETE FROM answers WHERE key IN (
        SELECT a.key FROM json_each(?) AS f CROSS JOIN answers AS a ON a.key = f.key WHERE a.asked_at < f.value
        UNION ${part("seasons")} UNION ${part("episodes")}) RETURNING key`,
      JSON.stringify(titles),
      JSON.stringify(seasons),
      JSON.stringify(episodes),
    );
    this.#toPurge(gone.toArray().map((row) => String(row.key)));
    this.#dropSearches(titles);
  }

  /** The searches that list a changed title: few, as each ends in a day, so all are read. The
   * title's own tag purges their edge copies. */
  #dropSearches(titles: Record<string, number>): void {
    const listed = this.#sql
      .exec(
        `WITH f AS MATERIALIZED (SELECT key, value FROM json_each(?))
        SELECT a.key, f.key AS title FROM answers AS a CROSS JOIN json_each(a.tags) AS t CROSS JOIN f ON f.key = t.value
        WHERE a.key >= '/search/' AND a.key < '/search0' AND a.asked_at < f.value`,
        JSON.stringify(titles),
      )
      .toArray();
    if (listed.length === 0) return;
    this.#sql.exec("DELETE FROM answers WHERE key IN (SELECT value FROM json_each(?))", JSON.stringify(listed.map((row) => row.key)));
    this.#toPurge(listed.map((row) => String(row.title)));
  }

  #sweep({ now }: { now: number }): void {
    const gone = this.#sql.exec("DELETE FROM answers WHERE expires_at <= ? RETURNING key", now).toArray();
    // A search's tags are its results' own, and its edge copy ends with its row.
    this.#toPurge(gone.map((row) => String(row.key)).filter((key) => !key.startsWith("/search/")));
  }

  #shorten({ until }: { until: number }): void {
    this.#sql.exec("UPDATE answers SET expires_at = ? WHERE expires_at > ?", until, until);
    this.#toPurge([EVERYTHING]);
  }

  #toPurge(tags: string[]): void {
    if (tags.length > 0) this.#sql.exec("INSERT OR IGNORE INTO purges (tag) SELECT value FROM json_each(?)", JSON.stringify(tags));
  }

  #positions(): Record<string, { through: number; ran_at: number }> {
    const rows = this.#sql.exec("SELECT name, through, ran_at FROM feeds WHERE through IS NOT NULL").toArray();
    return Object.fromEntries(rows.map((row) => [String(row.name), { through: Number(row.through), ran_at: Number(row.ran_at) }]));
  }

  #reached({ upstream, through, ran_at }: { upstream: string; through: number; ran_at: number }): void {
    this.#sql.exec(
      "INSERT INTO feeds (name, next_through, next_ran_at) VALUES (?, ?, ?) ON CONFLICT (name) DO UPDATE SET next_through = excluded.next_through, next_ran_at = excluded.next_ran_at",
      upstream,
      through,
      ran_at,
    );
    this.#settle();
  }

  /** Moves the feeds on if every purge so far succeeded. */
  #settle(): void {
    if (this.pending()) return;
    this.#sql.exec("UPDATE feeds SET through = next_through, ran_at = next_ran_at, next_through = NULL, next_ran_at = NULL WHERE next_through IS NOT NULL");
  }

  /** Whether edge copies wait to be purged. */
  pending(): boolean {
    return this.#sql.exec("SELECT 1 FROM purges LIMIT 1").toArray().length > 0;
  }

  /** Purges what one minute allows. What fails stays for the next round. */
  async purge(purge: Purge): Promise<void> {
    for (let call = 0; call < CALLS_A_ROUND; call++) {
      const tags = this.#sql.exec("SELECT tag FROM purges ORDER BY tag LIMIT ?", TAGS_A_CALL).toArray().map((row) => String(row.tag));
      if (tags.length === 0) break;
      const { success, errors } = await purge(tags[0] === EVERYTHING ? { purgeEverything: true } : { tags });
      if (!success) {
        console.error("purging the edge", JSON.stringify(errors));
        return;
      }
      this.#sql.exec("DELETE FROM purges WHERE tag IN (SELECT value FROM json_each(?))", JSON.stringify(tags));
    }
    this.#settle();
  }
}
