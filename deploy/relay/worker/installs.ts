// The hosted relay counts active installs per UTC day and version without storing ids. Each
// version has a sketch in memory; the Durable Object's SQLite holds one row per day, read in
// Cloudflare's Data Studio (crates/bowerbird-relay/README.md).
import { Sketch } from "./sketch.ts";

/** Bowerbird sends both on every call to a relay (`bowerbird-http`'s `VERSION_HEADER` and `INSTALL_HEADER`). */
export const VERSION_HEADER = "bowerbird-version";
export const INSTALL_HEADER = "bowerbird-install";

/** The part of a Durable Object's `ctx.storage.sql` used here. */
export type Sql = { exec(query: string, ...bindings: (string | number | null)[]): { toArray(): Record<string, unknown>[] } };

const ID = /^[A-Za-z0-9_-]{1,64}$/;
/** `X.Y.N`, as docs/release.md numbers builds; `+unstamped` and `+branch` ones are left out. */
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
/** As the relay's `/metrics`: past this many versions a day, the rest count as `other`. */
export const MAX_VERSIONS = 64;
const OTHER = "other";

const WRITE_MS = 60 * 60_000;
/** Cloudflare drops an idle Durable Object from memory after 70 seconds, with no notice. */
export const QUIET_MS = 30_000;

const dayOf = (now: number) => new Date(now).toISOString().slice(0, 10);

export class Installs {
  readonly #sql: Sql;
  #day: string;
  #versions = new Map<string, Sketch>();
  #unwritten = false;
  #writtenAt: number;
  #quiet: ReturnType<typeof setTimeout> | undefined;

  constructor(sql: Sql, now: number) {
    this.#sql = sql;
    this.#day = dayOf(now);
    this.#writtenAt = now;
    sql.exec("CREATE TABLE IF NOT EXISTS installs (day TEXT PRIMARY KEY, total INTEGER NOT NULL, versions TEXT NOT NULL, sketches TEXT)");
    const [row] = sql.exec("SELECT sketches FROM installs WHERE day = ?", this.#day).toArray();
    const kept: Record<string, string> = JSON.parse(String(row?.sketches ?? "{}"));
    for (const [version, text] of Object.entries(kept)) this.#versions.set(version, Sketch.fromText(text));
    this.#dropPastSketches();
  }

  /** Counts the install that `headers` of an answered request name; one without both in shape is not counted. */
  count(headers: Headers, now: number): void {
    const id = headers.get(INSTALL_HEADER);
    const version = headers.get(VERSION_HEADER);
    if (id === null || version === null || !ID.test(id) || !VERSION.test(version)) return;
    if (dayOf(now) !== this.#day) this.#nextDay(now);
    this.#add(version, id);
    if (!this.#unwritten) return;
    clearTimeout(this.#quiet);
    if (now - this.#writtenAt >= WRITE_MS) this.#write(now);
    else this.#quiet = setTimeout(() => this.#write(Date.now()), QUIET_MS);
  }

  #add(version: string, id: string): void {
    const name = this.#versions.has(version) || this.#versions.size < MAX_VERSIONS ? version : OTHER;
    const sketch = this.#versions.get(name) ?? new Sketch();
    this.#versions.set(name, sketch);
    if (sketch.add(id)) this.#unwritten = true;
  }

  #nextDay(now: number): void {
    clearTimeout(this.#quiet);
    if (this.#unwritten) this.#write(now);
    this.#day = dayOf(now);
    this.#versions = new Map();
    this.#unwritten = false;
    this.#dropPastSketches();
  }

  #write(now: number): void {
    const each = (value: (sketch: Sketch) => number | string) =>
      JSON.stringify(Object.fromEntries([...this.#versions].map(([version, sketch]) => [version, value(sketch)])));
    this.#sql.exec(
      "INSERT OR REPLACE INTO installs (day, total, versions, sketches) VALUES (?, ?, ?, ?)",
      this.#day,
      Sketch.union(this.#versions.values()).count(),
      each((sketch) => sketch.count()),
      each((sketch) => sketch.toText()),
    );
    this.#unwritten = false;
    this.#writtenAt = now;
  }

  /** A past day needs only its counts. */
  #dropPastSketches(): void {
    this.#sql.exec("UPDATE installs SET sketches = NULL WHERE day < ? AND sketches IS NOT NULL", this.#day);
  }
}

/** `request` as the container gets it: the relay never sees an install's id. */
export function forwarded(request: Request, target: string): Request {
  const sent = new Request(target, request);
  sent.headers.delete(INSTALL_HEADER);
  return sent;
}
