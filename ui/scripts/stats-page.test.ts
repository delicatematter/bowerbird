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

const TRACKERS = { scripts: [], trackers: [{ id: "lanternhall", name: "Lantern Hall" }] };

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
  const speed = graph(page, "bowerbird_downloads_speed_bytes");
  assert.deepEqual(legend(speed), ["↓ 1.5MB/s", "↑ 0B/s"]);
  assert.equal(points(speed, "down").length, 1);

  await poll();
  assert.equal(fetches, 2);
  assert.deepEqual(legend(speed), ["↓ 2.5MB/s", "↑ 0B/s"]);
  assert.equal(points(speed, "down").length, 2);
  // 20 calls in 10 s, 5 of them failed.
  assert.deepEqual(legend(graph(page, "bowerbird_indexer_requests_total")), ["Lantern Hall 120/m"]);
  const failures = page.findAll((element) => element.dataset.metric === "bowerbird_indexer_requests_total")[1];
  assert.deepEqual(legend(failures as HTMLElement), ["Lantern Hall 30/m"]);
  assert.deepEqual(legend(graph(page, "bowerbird_warnings")), ["Warnings 3"]);
});

// Mutation: no cap on series kept: the legend shows d97 to d100. No shift of old points: 300 points.
test("the window stays bounded over many polls", async () => {
  const text = (n: number) => `bowerbird_downloads_speed_bytes{direction="d${n}"} ${n}\nbowerbird_warnings{kind="file_gone"} ${n}`;
  const page = await mount(Stats, "/settings/stats", { "/metrics": metrics(text), tracker_list: TRACKERS });
  await poll(99);
  // The first eight series seen hold their places; the four highest of them are drawn.
  assert.deepEqual(legend(graph(page, "bowerbird_downloads_speed_bytes")), ["d8 8B/s", "d7 7B/s", "d6 6B/s", "d5 5B/s"]);
  await poll(200);
  const warnings = graph(page, "bowerbird_warnings");
  assert.equal(points(warnings, "").length, POINTS);
  assert.deepEqual(legend(warnings), ["Warnings 300"]);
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
