#!/usr/bin/env node
// The soak (docs/rehearsal.md): `setup` walks docs/shadow-run.md's steps against a
// running Bowerbird and Stubs; `sample` then writes one JSON line per hour on the
// Playground clock until `--hours` have passed on it.
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, openSync, readFileSync, readSync, statSync, closeSync } from "node:fs";
import { parseArgs } from "node:util";

const { values: opts, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    url: { type: "string", default: "http://127.0.0.1:33050" },
    token: { type: "string", default: "bbt_rehearsal-token" },
    // tmdb, torznab, qbittorrent, radarr, sonarr, jellyfin
    "stub-ports": { type: "string", default: "33051,33052,33053,33054,33055,33056" },
    clock: { type: "string" },
    dir: { type: "string" },
    hours: { type: "string", default: "180" },
    // Which Trouble the live Want's film has, as the Stubs log it at start.
    trouble: { type: "string", default: "stall" },
  },
});
const [command] = positionals;
const dir = opts.dir;
if (!dir || !opts.clock) throw new Error("--dir and --clock are required");
const [rate, since] = opts.clock.split("@").map(Number);
const ports = opts["stub-ports"].split(",");
const STUBS = Object.fromEntries(
  ["tmdb", "torznab", "qbittorrent", "radarr", "sonarr", "jellyfin"].map((name, i) => [name, ports[i]]),
);
const db = `${dir}/data/bowerbird.db`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const simNow = () => since + (Date.now() / 1000 - since) * rate;
const simHours = () => (simNow() - since) / 3600;
const iso = (seconds) => new Date(seconds * 1000).toISOString().replace(/\.\d+Z$/, "Z");

async function call(name, input = {}) {
  const response = await fetch(`${opts.url}/api/v1/operations/${name}`, {
    method: "POST",
    headers: { authorization: `Bearer ${opts.token}`, "content-type": "application/json" },
    body: JSON.stringify(input),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${name}: ${response.status} ${text}`);
  return JSON.parse(text);
}

const sql = (query) => {
  const out = execFileSync("sqlite3", ["-readonly", "-json", db, query], { timeout: 20_000 }).toString();
  return out.trim() ? JSON.parse(out) : [];
};

async function setup() {
  const log = (step, detail) => console.log(JSON.stringify({ step, sim_hours: +simHours().toFixed(1), ...detail }));
  // Step 4: the Library, the Indexer and the Jellyfin sink.
  const changes = [
    {
      kind: "library",
      id: "library",
      item: {
        roots: {
          films: { path: `${dir}/library/films` },
          shows: { path: `${dir}/library/shows` },
          new: { path: `${dir}/library/new` },
        },
        default_root: "new",
      },
    },
    { kind: "indexer", id: "week", item: { url: `http://127.0.0.1:${STUBS.torznab}/week/`, api_key: { env: "STUB_API_KEY" } } },
    { kind: "jellyfin_sink", id: "jellyfin", item: { url: `http://127.0.0.1:${STUBS.jellyfin}`, api_key: { env: "STUB_API_KEY" } } },
  ];
  const plan = await call("config_plan", { changes });
  await call("config_apply", { changes, base: plan.base });
  log("config_apply", {});
  // Step 5.
  const roots = await call("root_list");
  const probes = Object.entries(roots.roots).map(([id, r]) => [id, r.probe?.error ?? (r.probe?.found?.read_only ? "read-only" : "ok")]);
  log("root_list", { probes: Object.fromEntries(probes) });
  // Step 6: the first scan, as setup's import step runs it.
  const { schedules } = await call("schedule_list");
  await call("schedule_run", { schedule_id: schedules.find((s) => s.name === "library_scan").id });
  let unmatched;
  for (;;) {
    await sleep(2000);
    unmatched = await call("library_unmatched");
    const scanned = sql("SELECT count(*) AS n FROM media_file")[0]?.n ?? 0;
    if (scanned > 0) break;
  }
  log("scanned", { files: sql("SELECT count(*) AS n FROM media_file")[0].n, unmatched });
  // Step 7: until adopted_waiting stops falling for 10 s.
  let last;
  let moved = Date.now();
  let out;
  while (Date.now() - moved < 10_000) {
    out = await call("match_attempt_list", { limit: 1 });
    if (out.adopted_waiting !== last) [last, moved] = [out.adopted_waiting, Date.now()];
    await sleep(1000);
  }
  log("details", { matched: out.adopted_matched, waiting: out.adopted_waiting, needs_pick: out.total });
  // Steps 9 to 11.
  const takeover = { default_profile: "any", profiles: { "HD-1080p": "1080p", "Ultra-HD": "4k-preferred" } };
  const planned = await call("takeover", { ...takeover, plan: true });
  log("takeover_plan", { total: planned.total, counts: planned.counts });
  const applied = await call("takeover", takeover);
  log("takeover_apply", { total: applied.total, counts: applied.counts });
  const backup = await call("backup_create");
  log("backup_create", { name: backup.backup?.name ?? backup.name });
  await live();
}

// One Want live: the generated film of `--trouble` (default: its best Release stalls), so
// the live path gives up on it and places the next. The Stubs log each such film at start.
async function live() {
  const log = (step, detail) => console.log(JSON.stringify({ step, sim_hours: +simHours().toFixed(1), ...detail }));
  const named = readFileSync(`${dir}/stubs.log`, "utf8")
    .split("\n")
    .map((line) => line.replace(/\x1b\[[0-9;]*m/g, ""))
    .find((line) => line.includes("wanted film that goes wrong") && line.includes(`trouble="${opts.trouble}"`));
  const tmdb = Number(named?.match(/tmdb_id=(\d+)/)?.[1]);
  const wants = (await call("want_list", { limit: 500 })).items;
  const want = wants.find((w) => w.title.kind === "film" && w.title.ids.tmdb_id === tmdb);
  if (!want) {
    log("want_live", { error: `no Want for the film of trouble ${opts.trouble}`, tmdb });
    return;
  }
  await call("want_live", { want_id: want.id, live: true });
  log("want_live", { want_id: want.id, title: want.title.name, tmdb });
}

// Log lines since the last read, by level and by message.
let logOffset = 0;
function logCounts() {
  const path = `${dir}/log`;
  const size = statSync(path).size;
  if (size < logOffset) logOffset = 0;
  const fd = openSync(path, "r");
  const buffer = Buffer.alloc(size - logOffset);
  readSync(fd, buffer, 0, buffer.length, logOffset);
  closeSync(fd);
  const text = buffer.toString();
  const end = text.lastIndexOf("\n") + 1;
  logOffset += Buffer.byteLength(text.slice(0, end));
  const byLevel = {};
  const byMessage = {};
  for (const line of text.slice(0, end).split("\n")) {
    if (!line) continue;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      continue;
    }
    const level = entry.level ?? "?";
    byLevel[level] = (byLevel[level] ?? 0) + 1;
    const message = `${level} ${entry.fields?.message ?? entry.message ?? "?"}`;
    byMessage[message] = (byMessage[message] ?? 0) + 1;
  }
  return { byLevel, byMessage };
}

async function stubCalls() {
  const counts = {};
  for (const [name, port] of Object.entries(STUBS)) {
    try {
      counts[name] = (await (await fetch(`http://127.0.0.1:${port}/debug/requests`)).json()).requests;
    } catch {
      counts[name] = null;
    }
  }
  return counts;
}

function rssMb() {
  try {
    const pid = readFileSync(`${dir}/pid`, "utf8").trim();
    return Math.round(Number(execFileSync("ps", ["-o", "rss=", "-p", pid]).toString().trim()) / 102.4) / 10;
  } catch {
    return null;
  }
}

function database() {
  const tables = sql("SELECT name, sum(pgsize) AS bytes FROM dbstat GROUP BY name ORDER BY name");
  const rows = {};
  for (const { name } of sql("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")) {
    rows[name] = sql(`SELECT count(*) AS n FROM "${name}"`)[0].n;
  }
  const files = ["", "-wal"].map((suffix) => (existsSync(db + suffix) ? statSync(db + suffix).size : 0));
  return { bytes: Object.fromEntries(tables.map((t) => [t.name, t.bytes])), rows, file: files[0], wal: files[1] };
}

function jobs() {
  const byState = Object.fromEntries(sql("SELECT state, count(*) AS n FROM job GROUP BY state").map((r) => [r.state, r.n]));
  // A shadowed Job that chose for the same Parts what an earlier one did: a repeat.
  const repeats = sql(`
    WITH chosen AS (
      SELECT job.id, job.title_id, json_extract(job.release, '$.name') AS name,
             (SELECT group_concat(part_id) FROM (SELECT part_id FROM job_part WHERE job_id = job.id ORDER BY part_id)) AS parts
      FROM job WHERE state = 'shadowed')
    SELECT count(*) - count(DISTINCT title_id || '|' || parts || '|' || coalesce(name, '')) AS repeats,
           count(DISTINCT title_id) AS titles FROM chosen`)[0];
  return { by_state: byState, shadowed_repeats: repeats.repeats, shadowed_titles: repeats.titles };
}

async function metrics() {
  const text = await (await fetch(`${opts.url}/metrics`)).text();
  const wanted = /^bowerbird_(jobs_finished_total|feed_releases_matched_total|parts|indexer_failing|feed_poll_failing|indexer_last_read_age_seconds|sink_behind_seconds|adopted_titles|library_scan_files|backups?_\w+|events?_\w+|wants?\w*|warnings?\w*)/;
  const values = {};
  for (const line of text.split("\n")) {
    if (line.startsWith("#") || !wanted.test(line)) continue;
    const at = line.lastIndexOf(" ");
    values[line.slice(0, at)] = Number(line.slice(at + 1));
  }
  return values;
}

async function sample() {
  // Setup is not part of the soak.
  logOffset = statSync(`${dir}/log`).size;
  const out = `${dir}/samples.jsonl`;
  const until = Number(opts.hours);
  let next = Math.floor(simHours()) + 1;
  while (next <= until) {
    while (simHours() < next) await sleep(200);
    const at = simNow();
    const line = { sim_hours: next, sim_at: iso(at), real_at: new Date().toISOString() };
    try {
      line.memory_mb = rssMb();
      line.stubs = await stubCalls();
      line.log = logCounts();
      line.db = database();
      line.jobs = jobs();
      line.events = Object.fromEntries(sql("SELECT name, count(*) AS n FROM event GROUP BY name").map((r) => [r.name, r.n]));
      line.warnings = Object.fromEntries(sql("SELECT kind, count(*) AS n FROM warning GROUP BY kind").map((r) => [r.kind, r.n]));
      const wouldTake = await call("would_take_list", { limit: 1 });
      line.would_take = { total: wouldTake.total, bytes: wouldTake.bytes, by_level: wouldTake.by_level, by_indexer: wouldTake.by_indexer };
      line.wants = (await call("want_list", { limit: 1 })).total;
      line.backups = (await call("backup_list")).backups.map((b) => b.name);
      line.feed = (await call("feed_list")).feeds;
      line.metrics = await metrics();
    } catch (error) {
      line.error = String(error.message ?? error);
    }
    appendFileSync(out, `${JSON.stringify(line)}\n`);
    next += 1;
  }
}

if (command === "setup") await setup();
else if (command === "live") await live();
else if (command === "sample") await sample();
else throw new Error("setup or sample");
process.exit();
