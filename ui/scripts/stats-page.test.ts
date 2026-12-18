// pnpm test
// #1519: the Stats page polls `/metrics` while it shows, keeps a bounded window in memory, and with metrics
// off shows only the way to the switch. The clock and the poll timer are node's mocks, so a poll is a tick.
// Mocked once for the file: a reset numbers timers from 1 again, and a stale `clearInterval` from the
// last page's Live hub then cleared this page's timer.
import assert from "node:assert/strict";
import { after, beforeEach, mock, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, settle, words, type Page } from "./page.ts";

const { Stats } = await load<{ Stats: ComponentType }>("pages/Stats.tsx");
const { POINTS, POLL_SECONDS, METRICS_SWITCH } = await load<typeof import("../src/stats.ts")>("stats.ts");

const TRACKERS = { trackers: [{ id: "lanternhall", name: "Lantern Hall" }] };

let fetches = 0;
let visibility: DocumentVisibilityState = "visible";

mock.timers.enable({ apis: ["setInterval", "Date"], now: 0 });
Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });

beforeEach(() => {
  fetches = 0;
  visibility = "visible";
});

after(async () => {
  await done();
  mock.timers.reset();
});

/** The stand-in `/metrics`: the text of the nth fetch, counting from 1. */
const metrics = (text: (n: number) => string, status = 200) => () => {
  fetches += 1;
  return new Response(status === 200 ? text(fetches) : "", { status });
};

/** `times` polls, each fetched at its tick; their answers land together. */
async function poll(times = 1) {
  mock.timers.tick(POLL_SECONDS * 1000 * times);
  await settle();
}

const graph = (page: Page, metric: string) => {
  const [found] = page.findAll((element) => element.dataset.metric === metric);
  assert.ok(found, `no graph of ${metric}`);
  return found;
};
const legend = (figure: HTMLElement) => [...figure.querySelectorAll("li")].map((li) => words(li));
const points = (figure: HTMLElement, series: string) =>
  [...figure.querySelectorAll(`polyline[data-series="${series}"]`)].flatMap((line) => (line.getAttribute("points") ?? "").split(" ").filter(Boolean));

// Mutation: the page drawing graphs whatever the answer's status: graphs show under the line.
test("with metrics off the page shows only the link to the switch", async () => {
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(() => "", 404), tracker_list: TRACKERS });
  assert.equal(page.text(), "StatsMetrics off · observability.metrics");
  assert.equal(page.find("observability.metrics", "a").getAttribute("href"), METRICS_SWITCH);
  assert.equal(page.findAll((element) => element.tagName === "FIGURE").length, 0);
});

// Mutation: the counter drawn as its total, not its rate: Tracker calls reads 50/m and 110/m.
test("two polls draw two points, and the numbers shown are the endpoint's", async () => {
  const text = (n: number) =>
    [
      "# TYPE bowerbird_downloads_speed_bytes gauge",
      `bowerbird_downloads_speed_bytes{direction="down"} ${n === 1 ? 1_500_000 : 2_500_000}`,
      'bowerbird_downloads_speed_bytes{direction="up"} 0',
      `bowerbird_indexer_requests_total{indexer="lanternhall",outcome="ok"} ${n === 1 ? 40 : 55}`,
      `bowerbird_indexer_requests_total{indexer="lanternhall",outcome="rate_limited"} ${n === 1 ? 10 : 15}`,
      'bowerbird_warnings{kind="file_gone"} 2',
      'bowerbird_warnings{kind="read_only"} 1',
      'bowerbird_operation_duration_seconds_bucket{le="+Inf"} 3',
    ].join("\n");
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });

  await poll();
  assert.equal(fetches, 2);
  const speed = graph(page, "bowerbird_downloads_speed_bytes");
  assert.deepEqual(legend(speed), ["↓ 2.5MB/s", "↑ 0B/s"]);
  assert.equal(points(speed, "down").length, 2);
  // 20 calls in 10 s, 5 of them failed.
  assert.deepEqual(legend(graph(page, "bowerbird_indexer_requests_total")), ["Lantern Hall 120/m 70 total"]);
  const failures = page.findAll((element) => element.dataset.metric === "bowerbird_indexer_requests_total")[1];
  assert.deepEqual(legend(failures as HTMLElement), ["Lantern Hall 30/m 15 total"]);
  assert.deepEqual(legend(graph(page, "bowerbird_warnings")), ["Warnings 3"]);
});

// #2195: a box with no line read as broken.
// Mutation: drawing a graph whose series hold one value each: Warnings shows an empty plot, not Waiting.
// #2618, mutation: the quiet list drawn as a figure each: eight boxes a screen tall hold one word apiece.
test("before the second poll every graph reads Waiting", async () => {
  const text = () => 'bowerbird_warnings{kind="file_gone"} 2\nbowerbird_indexer_requests_total{indexer="lanternhall",outcome="ok"} 40';
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  assert.equal(page.findAll((element) => element.tagName === "FIGURE").length, 0);
  const quiet = page.findAll((element) => element.tagName === "LI" && element.querySelector("h2") !== null);
  assert.equal(quiet.length, 8);
  for (const one of quiet) assert.equal(one.querySelector(".stats-none")?.textContent, "Waiting", one.dataset.metric);
});

// Mutation: the total dropped from a counter's figure: Tracker calls reads 0/m after calls an earlier poll counted.
test("from the second poll a graph the server has no series for says None, beside the totals it counted", async () => {
  const text = () => 'bowerbird_indexer_requests_total{indexer="lanternhall",outcome="ok"} 40';
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  await poll();
  assert.deepEqual(legend(graph(page, "bowerbird_indexer_requests_total")), ["Lantern Hall 0/m 40 total"]);
  const quiet = page.findAll((element) => element.tagName === "LI" && element.querySelector("h2") !== null);
  const failures = quiet.find((one) => words(one.querySelector("h2") as HTMLElement) === "Tracker failures");
  assert.equal(failures?.querySelector(".stats-none")?.textContent, "None");
  assert.equal(quiet.find((one) => words(one.querySelector("h2") as HTMLElement) === "Releases")?.querySelector(".stats-none")?.textContent, "None");
});

// Mutations: a fixed half-hour time axis puts the second point at 3.4, not 600.0; the scale's top left at
// the peak reads 120/m; a counter's rate drawn only at its own poll leaves Tracker calls reading Nothing.
test("from the second poll a graph draws its line across, its scale and its time range", async () => {
  const text = (n: number) =>
    [
      `bowerbird_indexer_requests_total{indexer="lanternhall",outcome="ok"} ${n === 1 ? 40 : 60}`,
      'bowerbird_warnings{kind="file_gone"} 3',
      "bowerbird_metadata_requests_total{source=\"tmdb\",answer=\"cache\"} 5",
    ].join("\n");
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  await poll();
  const warnings = graph(page, "bowerbird_warnings");
  assert.deepEqual(points(warnings, ""), ["0.0,48.0", "600.0,48.0"]);
  const scale = (figure: HTMLElement) => [...figure.querySelectorAll("[data-scale]")].map((span) => span.textContent);
  assert.deepEqual(scale(warnings), ["5", "0"]);
  assert.deepEqual(
    [...warnings.querySelectorAll("[data-time]")].map((span) => span.textContent),
    ["10 s ago", "just now"],
  );
  // 20 calls in 10 s is 120/m; the scale tops at the next 1, 2 or 5. The rate holds across its interval.
  const calls = graph(page, "bowerbird_indexer_requests_total");
  assert.deepEqual(scale(calls), ["200/m", "0"]);
  assert.deepEqual(points(calls, "lanternhall"), ["0.0,48.0", "600.0,48.0"]);
  // A counter that did not move draws a flat line at 0 under a scale of 1/m.
  const metadata = graph(page, "bowerbird_metadata_requests_total");
  assert.deepEqual(scale(metadata), ["1/m", "0"]);
  assert.deepEqual(legend(metadata), ["Cached 0/m 5 total"]);
  assert.equal(metadata.querySelector(".stats-none"), null);
});

// Mutation: no cap on series kept: the legend shows d97 to d100. No shift of old points: 300 points.
test("the window stays bounded over many polls", async () => {
  // The nth poll lists d1 to dn, each holding its number.
  const text = (n: number) =>
    [...Array.from({ length: n }, (_, i) => `bowerbird_downloads_speed_bytes{direction="d${i + 1}"} ${i + 1}`), `bowerbird_warnings{kind="file_gone"} ${n}`].join(
      "\n",
    );
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  await poll(99);
  // The first eight series seen hold their places; the four highest of them are drawn.
  assert.deepEqual(legend(graph(page, "bowerbird_downloads_speed_bytes")), ["d8 8B/s", "d7 7B/s", "d6 6B/s", "d5 5B/s"]);
  await poll(200);
  const warnings = graph(page, "bowerbird_warnings");
  assert.equal(points(warnings, "").length, POINTS);
  assert.deepEqual(legend(warnings), ["Warnings 300"]);
});

// Mutation: a counter's run starting at the poll before its first value: once the window is full, at[-1] gives NaN.
test("a counter keeps its line once the window is full", async () => {
  const text = (n: number) => `bowerbird_indexer_requests_total{indexer="lanternhall",outcome="ok"} ${n * 10}`;
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  // One at a time: polls ticked together land at one moment, which a counter reads as no interval.
  for (let i = 0; i < POINTS + 1; i += 1) await poll();
  const line = points(graph(page, "bowerbird_indexer_requests_total"), "lanternhall");
  assert.ok(!line.some((point) => point.includes("NaN")), line[0]);
  assert.equal(line[0]?.split(",")[0], "0.0");
  assert.equal(line[line.length - 1]?.split(",")[0], "600.0");
});

// Mutation: the visibility listener left out: the hidden tab fetches 30 more times.
test("a hidden tab stops polling, and polls again when shown", async () => {
  await mount(Stats, "/settings/stats", { "/metrics": metrics(() => 'bowerbird_warnings{kind="file_gone"} 1'), tracker_list: TRACKERS });
  assert.equal(fetches, 1);
  visibility = "hidden";
  document.dispatchEvent(new Event("visibilitychange"));
  await poll(30);
  assert.equal(fetches, 1);
  visibility = "visible";
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  assert.equal(fetches, 2);
});
