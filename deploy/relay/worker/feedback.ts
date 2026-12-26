// `POST /feedback`: a report an agent sends about Bowerbird, stored in D1 under the install's id.
// Answered in the Worker, so reports reach neither the Durable Object nor the container. The text
// is a stranger's: stored as data, never logged and never served.
import { INSTALL_HEADER, VERSION_HEADER } from "./installs.ts";

export const FEEDBACK_PATH = "/feedback";
/** Of a report's texts together, in code points, as Bowerbird's own check (`crates/bowerbird/src/feedback.rs`). */
export const MAX_CHARS = 1000;
/** 1,000 characters, each up to 6 bytes once JSON escapes it, and the field names. */
export const MAX_BYTES = 8 * 1024;
export const INSTALL_A_DAY = 20;
export const ALL_A_DAY = 2000;
export const KEPT_DAYS = 180;
const DAY_MS = 24 * 60 * 60_000;

const ID = /^[A-Za-z0-9_-]{1,64}$/;
const REPORT = /^feedback_[A-Za-z0-9]{17}$/;
/** `X.Y.N`, and a build off main's `X.Y.0+branch`. */
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}(\+[a-z]{1,20})?$/;
const TEXTS = ["about", "doing", "happened", "expected", "feedback"] as const;
const KINDS = ["film", "show"];

type Statement = {
  bind(...values: (string | number | null)[]): Statement;
  run(): Promise<{ meta: { changes: number } }>;
  first<T>(column: string): Promise<T | null>;
};
/** The part of a D1 database used here. */
export type Db = { prepare(query: string): Statement };
type Report = { id: string } & Partial<Record<(typeof TEXTS)[number] | "kind", string>>;

const dayOf = (now: number) => new Date(now).toISOString().slice(0, 10);

/** In the shape of the relay's own refusals. */
function refused(status: number, error: string, headers: Record<string, string> = {}): Response {
  return Response.json({ error }, { status, headers: { "cache-control": "no-store", ...headers } });
}

export async function feedback(request: Request, db: Db, now: number): Promise<Response> {
  if (request.method !== "POST") return refused(405, "method", { allow: "POST" });
  const install = request.headers.get(INSTALL_HEADER);
  const version = request.headers.get(VERSION_HEADER);
  if (install === null || !ID.test(install)) return refused(400, "install");
  if (version === null || !VERSION.test(version)) return refused(400, "version");
  const body = await limited(request);
  if (body === null) return refused(413, "too_large");
  const report = parsed(body);
  if (typeof report === "string") return refused(400, report);
  try {
    const full = await store(db, dayOf(now), install, version, report);
    if (full === null) return new Response(null, { status: 204, headers: { "cache-control": "no-store" } });
    return refused(429, full, { "retry-after": String(Math.ceil((DAY_MS - (now % DAY_MS)) / 1000)) });
  } catch (error) {
    console.error("storing feedback", error);
    return refused(503, "feedback_unavailable");
  }
}

/** The body as text, or null once it passes `MAX_BYTES`: the rest is not read. */
async function limited(request: Request): Promise<string | null> {
  const decoder = new TextDecoder();
  let text = "";
  let size = 0;
  for await (const part of request.body ?? []) {
    size += part.length;
    if (size > MAX_BYTES) return null;
    text += decoder.decode(part, { stream: true });
  }
  return text + decoder.decode();
}

/** The report in `body`, or why it is refused. */
function parsed(body: string): Report | string {
  let sent: unknown;
  try {
    sent = JSON.parse(body);
  } catch {
    return "json";
  }
  if (sent === null || typeof sent !== "object" || Array.isArray(sent)) return "json";
  const { id, ...fields } = sent as Record<string, unknown>;
  if (typeof id !== "string" || !REPORT.test(id)) return "id";
  const report: Report = { id };
  let length = 0;
  for (const [name, value] of Object.entries(fields)) {
    if (name === "kind") {
      if (typeof value !== "string" || !KINDS.includes(value)) return "kind";
      report.kind = value;
      continue;
    }
    const text = TEXTS.find((known) => known === name);
    if (text === undefined || typeof value !== "string") return "field";
    if (value.trim() === "") continue;
    length += [...value].length;
    if (length > MAX_CHARS) return "too_long";
    report[text] = value;
  }
  return Object.keys(report).length > 1 ? report : "empty";
}

/** Stores `report` unless it is stored already, or answers which of the day's limits is reached.
 * One statement, so reports that come together cannot pass a limit. */
async function store(db: Db, day: string, install: string, version: string, report: Report): Promise<string | null> {
  const { meta } = await db
    .prepare(
      `INSERT INTO feedback (day, install, version, report, about, kind, doing, happened, expected, feedback)
      SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
      WHERE (SELECT count(*) FROM feedback WHERE day = ?1 AND install = ?2) < ${INSTALL_A_DAY}
        AND (SELECT count(*) FROM feedback WHERE day = ?1) < ${ALL_A_DAY}
      ON CONFLICT (report) DO NOTHING`,
    )
    .bind(day, install, version, report.id, report.about ?? null, report.kind ?? null, report.doing ?? null, report.happened ?? null, report.expected ?? null, report.feedback ?? null)
    .run();
  if (meta.changes > 0) return null;
  const stored = await db.prepare("SELECT count(*) AS stored FROM feedback WHERE report = ?1").bind(report.id).first<number>("stored");
  if ((stored ?? 0) > 0) return null;
  const own = await db.prepare("SELECT count(*) AS sent FROM feedback WHERE day = ?1 AND install = ?2").bind(day, install).first<number>("sent");
  return (own ?? 0) >= INSTALL_A_DAY ? "install_limit" : "daily_limit";
}

/** Deletes the reports of `KEPT_DAYS` days ago and before. */
export async function forget(db: Db, now: number): Promise<void> {
  await db.prepare("DELETE FROM feedback WHERE day <= ?1").bind(dayOf(now - KEPT_DAYS * DAY_MS)).run();
}
