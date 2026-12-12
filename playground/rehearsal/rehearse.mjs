#!/usr/bin/env node
// Drives a rehearsal against a running Bowerbird and Stubs, printing one JSON line per step:
// wall time, calls each Stub took, peak memory of the Bowerbird process, database size.
// Usage: docs/rehearsal.md.
import { execFileSync } from "node:child_process";
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: opts, positionals: steps } = parseArgs({
  allowPositionals: true,
  options: {
    url: { type: "string", default: "http://127.0.0.1:7979" },
    token: { type: "string", default: "bbt_rehearsal-token" },
    pid: { type: "string" },
    data: { type: "string", default: "/tmp/bowerbird-rehearsal/data" },
    // tmdb, torznab, qbittorrent, radarr, sonarr
    "stub-ports": { type: "string", default: "7980,7981,7982,7983,7984" },
  },
});
const STUBS = Object.fromEntries(
  ["tmdb", "torznab", "qbittorrent", "radarr", "sonarr"].map((name, i) => [name, opts["stub-ports"].split(",")[i]]),
);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let peakKb = 0;
const rss = () => {
  try {
    peakKb = Math.max(peakKb, Number(execFileSync("ps", ["-o", "rss=", "-p", opts.pid]).toString().trim()));
  } catch {}
};
setInterval(rss, 200).unref();

async function call(name, input = {}) {
  const started = performance.now();
  const response = await fetch(`${opts.url}/api/v1/operations/${name}`, {
    method: "POST",
    headers: { authorization: `Bearer ${opts.token}`, "content-type": "application/json" },
    body: JSON.stringify(input),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${name}: ${response.status} ${text}`);
  return { ms: Math.round((performance.now() - started) * 10) / 10, bytes: text.length, out: JSON.parse(text) };
}

async function stubCalls() {
  const counts = {};
  for (const [name, port] of Object.entries(STUBS)) {
    counts[name] = (await (await fetch(`http://127.0.0.1:${port}/debug/requests`)).json()).requests;
  }
  return counts;
}

function dbMb() {
  const files = readdirSync(opts.data).filter((f) => f.includes(".db"));
  return Math.round(files.reduce((n, f) => n + statSync(join(opts.data, f)).size, 0) / 1e4) / 100;
}

async function step(name, run) {
  const before = await stubCalls();
  const started = performance.now();
  const extra = await run();
  const after = await stubCalls();
  rss();
  const stubs = Object.fromEntries(Object.keys(after).map((k) => [k, after[k] - before[k]]));
  const seconds = Math.round(performance.now() - started) / 1000;
  console.log(JSON.stringify({ step: name, seconds, stubs, peak_mb: Math.round(peakKb / 102.4) / 10, db_mb: dbMb(), ...extra }));
}

// Any key: the Stubs take one.
const sources = () => ({
  radarr_url: `http://127.0.0.1:${STUBS.radarr}`,
  radarr_api_key: "rehearsal",
  sonarr_url: `http://127.0.0.1:${STUBS.sonarr}`,
  sonarr_api_key: "rehearsal",
});

const importRun = async () => {
  await call("import_run", sources());
  let out;
  do {
    await sleep(200);
    ({ out } = await call("import_get"));
  } while (out.running);
  return { counts: out.counts, error: out.error };
};

const STEPS = {
  scan: () =>
    call("library_scan").then(({ ms, bytes, out }) => ({
      ms,
      bytes,
      roots: Object.fromEntries(
        Object.entries(out.roots).map(([id, r]) => [id, { adopted: r.adopted, unmatched: r.unmatched }]),
      ),
    })),
  // Until nothing has moved for 10 s; its time is to the last move.
  metadata: async () => {
    let last;
    let moved = performance.now();
    const started = moved;
    let out;
    while (performance.now() - moved < 10_000) {
      ({ out } = await call("match_attempt_list", { limit: 1 }));
      if (out.adopted_waiting !== last) [last, moved] = [out.adopted_waiting, performance.now()];
      await sleep(500);
    }
    return { to_last_match_s: Math.round(moved - started) / 1000, matched: out.adopted_matched, waiting: last };
  },
  import: importRun,
  // `feeds:180`: shadow mode, Feeds polling, for that many seconds.
  feeds: (seconds) => sleep(Number(seconds) * 1000).then(() => ({})),
  // `events:30000`: as many Events, tags added and removed four at a time.
  events: async (count) => {
    const { out } = await call("title_list", { limit: 500 });
    const ids = out.items.map((t) => t.title.id);
    let next = 0;
    const worker = async () => {
      for (let i = next++; i < Number(count); i = next++) {
        const name = Math.floor(i / ids.length) % 2 === 0 ? "tag_add" : "tag_remove";
        await call(name, { title_id: ids[i % ids.length], tag: "rehearsal" });
      }
    };
    await Promise.all([worker(), worker(), worker(), worker()]);
    return {};
  },
  operations: async () => {
    const timed = {};
    const time = async (label, name, input) => {
      const { ms, bytes, out } = await call(name, input);
      timed[label] = { ms, kb: Math.round(bytes / 1024) };
      return out;
    };
    const { total } = await time("title_list", "title_list", {});
    await time("title_list last page", "title_list", { offset: Math.max(total - 100, 0) });
    await time("title_list 500", "title_list", { limit: 500 });
    await time("title_list name", "title_list", { name: "the" });
    await time("want_list", "want_list", {});
    await time("want_list 500", "want_list", { limit: 500 });
    await time("job_list 500", "job_list", { limit: 500 });
    await time("event_list 50", "event_list", { limit: 50 });
    await time("event_list 500", "event_list", { limit: 500 });
    await time("match_attempt_list 500", "match_attempt_list", { limit: 500 });
    await time("library_unmatched", "library_unmatched", {});
    await time("library_unmatched 500", "library_unmatched", { limit: 500 });
    await time("library_unmatched extra_video", "library_unmatched", { reasons: ["extra_video"] });
    await time("warning_list", "warning_list", {});
    await time("import_check", "import_check", sources());
    const shows = (await call("title_list", { kinds: ["show"], limit: 500 })).out.items;
    const longest = shows.reduce((a, b) => (b.parts_out > a.parts_out ? b : a));
    await time("title_get longest show", "title_get", { title_id: longest.title.id });
    const started = performance.now();
    const metrics = await (await fetch(`${opts.url}/metrics`)).text();
    timed["/metrics"] = { ms: Math.round(performance.now() - started), kb: Math.round(metrics.length / 1024) };
    return { timed };
  },
};

for (const spec of steps) {
  const [name, arg] = spec.split(":");
  if (!STEPS[name]) throw new Error(`no step ${name}: ${Object.keys(STEPS).join(", ")}`);
  await step(spec, () => STEPS[name](arg));
}
process.exit();
