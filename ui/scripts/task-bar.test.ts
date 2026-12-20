// pnpm test
// #2663: the top menu's Task bar, on every page while a Task waits, gone once none does; a click
// lists the run's Tasks with their states, and a queued one can be canceled.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { act } from "react";
import { calls, done, load, mount, stepped, type Answers } from "./page.ts";
import { scrollToEnd, scrollToTop } from "./scroll.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const AT = "2026-12-14T10:00:00Z";
const ALIVE = new Date(Date.now() - 3 * 60 * 1000).toISOString();

const task = (id: string, name: string, change: object, state: string, reason: string | null = null, file: string | null = null) => ({
  id,
  name,
  file,
  change: { title_id: `title_${id}`, ...change },
  state,
  queued_at: AT,
  last_alive_at: state === "running" ? ALIVE : null,
  ended_at: null,
  reason,
  searching: false,
});

const TASKS = [
  task("t1", "Amber Field", { kind: "title.set_profile", profile_id: "uhd" }, "done"),
  task("t2", "Birch Lane", { kind: "file.move", media_path_id: "archive" }, "failed", "changed since the plan", "Birch Lane (2019)/Birch Lane (2019).mkv"),
  task("t3", "Cedar Point", { kind: "title.remove" }, "running"),
  task("t4", "Dune Road", { kind: "file.move", media_path_id: "archive" }, "queued", null, "Dune Road (2019)/Dune Road (2019).en.srt"),
];

const run = (tasks: typeof TASKS) => ({
  queued: tasks.filter((t) => t.state === "queued").length,
  running: tasks.filter((t) => t.state === "running"),
  done: tasks.filter((t) => t.state === "done").length,
  failed: tasks.filter((t) => t.state === "failed").length,
  canceled: tasks.filter((t) => t.state === "canceled").length,
  titles: [],
  items: tasks,
  total: tasks.length,
  next_offset: null,
});

/** `run`'s answer cut to one page, as the engine pages it. */
const paged = (tasks: typeof TASKS, args: Record<string, unknown>) => {
  const offset = (args.offset as number | undefined) ?? 0;
  const limit = (args.limit as number | undefined) ?? 100;
  const end = Math.min(offset + limit, tasks.length);
  return { ...run(tasks), items: tasks.slice(offset, end), next_offset: end < tasks.length ? end : null };
};

let tasks = TASKS;

const answers: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: AT },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  want_list: { items: [], total: 0, next_offset: null, by_state: [], open: 0 },
  job_list: { items: [], total: 0, next_offset: null },
  warning_list: { items: [], total: 0, next_offset: null },
  task_list: (args: Record<string, unknown>) => paged(tasks, args),
  task_cancel: (args) => {
    tasks = tasks.map((t) => (t.id === args.task_id ? { ...t, state: "canceled" } : t));
    return { task_id: args.task_id };
  },
};

const bar = () => document.querySelector(".task-bar");
// A Nudge's re-read waits a moment, so the clock is moved past it.
const nudge = () => stepped(() => act(async () => emit({ kind: "nudge", nudge: { name: "task" } })));

for (const page of ["/wants", "/activity", "/settings/account"]) {
  test(`on ${page} the bar shows the Tasks ended of all and the one running`, async () => {
    tasks = TASKS;
    await mount(App, page, answers);
    assert.equal(bar()?.querySelector(".task-progress")?.textContent, "2 / 4Cedar Point");
  });
}

test("a click lists the run's Tasks with their states; a failed one says why behind its mark", async () => {
  tasks = TASKS;
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("2 / 4Cedar Point", "button"));
  const rows = [...document.querySelectorAll(".task-list tr")].map((row) => {
    const cells = [...row.querySelectorAll("td")];
    return [cells[0]?.textContent, cells[1]?.textContent, cells[2]?.textContent, row.querySelector(".task-state")?.textContent];
  });
  assert.deepEqual(rows, [
    ["Amber Field", "Profile uhd", "", "Done"],
    ["Birch Lane", "Move to archive", "Birch Lane (2019).mkv", "Failed"],
    ["Cedar Point", "Remove", "", "Running"],
    ["Dune Road", "Move to archive", "Dune Road (2019).en.srt", "Queued"],
  ]);
  assert.ok(document.querySelector(".task-failed .help-mark"), "the reason's mark");
});

// #2697. Mutation: the running row without its alive mark: its state cell reads "Running".
test("the running Task's row shows when its handler last worked on it", async () => {
  tasks = TASKS;
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("2 / 4Cedar Point", "button"));
  const cells = document.querySelectorAll(".task-list .task-running td");
  assert.equal(cells[3]?.textContent, "Running · 3 min ago");
  assert.equal(document.querySelectorAll(".task-alive").length, 1, "only the running row");
});

// #2690. Mutation: changeWords without its title.refresh case: the refresh row's cell is empty.
test("a refresh and a scan read by their kind, the scan named by its Media path", async () => {
  tasks = [
    task("t1", "Amber Field", { kind: "title.refresh" }, "done"),
    task("t2", "archive", { kind: "media_path.scan", media_path_id: "archive" }, "running"),
  ];
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("1 / 2archive", "button"));
  const rows = [...document.querySelectorAll(".task-list tr")].map((row) => [...row.querySelectorAll("td")].slice(0, 2).map((cell) => cell.textContent));
  assert.deepEqual(rows, [
    ["Amber Field", "Refresh"],
    ["archive", "Scan"],
  ]);
});

// #2792. Mutation: changeWords without its title.search case: the row's cell is empty.
test("a Title's one search reads Search", async () => {
  tasks = [task("t1", "Amber Field", { kind: "title.search" }, "running")];
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("0 / 1Amber Field", "button"));
  const cells = [...document.querySelectorAll(".task-list tr td")].slice(0, 2).map((cell) => cell.textContent);
  assert.deepEqual(cells, ["Amber Field", "Search"]);
});

// #2736. Mutation: the row reading TASK_WORDS alone: it says Running.
test("a running Profile change waiting for its search says Searching in its row and the bar", async () => {
  tasks = [
    task("t1", "Amber Field", { kind: "title.set_profile", profile_id: "uhd" }, "done"),
    { ...task("t2", "Birch Lane", { kind: "title.set_profile", profile_id: "uhd" }, "running"), searching: true },
  ];
  const page = await mount(App, "/wants", answers);
  assert.equal(bar()?.querySelector(".task-progress")?.textContent, "1 / 2Birch Lane · Searching");
  await page.click(page.find("1 / 2Birch Lane · Searching", "button"));
  assert.equal(document.querySelectorAll(".task-list .task-running td")[3]?.textContent, "Searching · 3 min ago");
});

// #2933. Mutation: the bar drawing only the first running Task: it names Birch Lane alone.
test("every running Task shows in the bar and as a Running row in the list", async () => {
  tasks = [
    task("t1", "Amber Field", { kind: "title.remove" }, "done"),
    task("t2", "Birch Lane", { kind: "file.move", media_path_id: "archive" }, "running", null, "Birch Lane (2019)/Birch Lane (2019).mkv"),
    { ...task("t3", "Cedar Point", { kind: "title.set_profile", profile_id: "uhd" }, "running"), searching: true },
    task("t4", "Dune Road", { kind: "title.set_locked", locked: true }, "running"),
    task("t5", "Elm Street", { kind: "title.remove" }, "queued"),
  ];
  const page = await mount(App, "/wants", answers);
  const names = [...document.querySelectorAll(".task-progress .task-name")].map((name) => name.textContent);
  assert.deepEqual(names, ["Birch Lane · Birch Lane (2019).mkv", "Cedar Point · Searching", "Dune Road"]);
  await page.click(page.find("1 / 5Birch Lane · Birch Lane (2019).mkvCedar Point · SearchingDune Road", "button"));
  const running = [...document.querySelectorAll(".task-list .task-running")].map((row) => [row.querySelector("td")?.textContent, row.querySelector(".task-state")?.textContent]);
  assert.deepEqual(running, [
    ["Birch Lane", "Running"],
    ["Cedar Point", "Searching"],
    ["Dune Road", "Running"],
  ]);
});

test("a queued Task's Cancel cancels it", async () => {
  tasks = TASKS;
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("2 / 4Cedar Point", "button"));
  await page.click(page.find("Cancel", "button"));
  assert.deepEqual(calls.filter((c) => c.name === "task_cancel").map((c) => c.args), [{ task_id: "t4" }]);
  await nudge();
  assert.equal(document.querySelector(".task-list .task-canceled td")?.textContent, "Dune Road");
});

test("the bar is gone once no Task waits", async () => {
  tasks = TASKS;
  await mount(App, "/wants", answers);
  assert.ok(bar());
  tasks = TASKS.map((t) => (t.state === "running" || t.state === "queued" ? { ...t, state: "done" } : t));
  await nudge();
  assert.equal(bar(), null);
});

// #2673. Mutation: TaskTable reading one page: the list stops at 200.
test("the list of a run of 600 Tasks reads on past its first page as it scrolls", async () => {
  tasks = Array.from({ length: 600 }, (_, n) => task(`t${n}`, `Title ${n}`, { kind: "title.remove" }, n === 0 ? "running" : "queued"));
  scrollToTop();
  const page = await mount(App, "/wants", answers);
  await page.click(page.find("0 / 600Title 0", "button"));
  assert.equal(document.querySelectorAll(".task-list tr").length, 200);
  await scrollToEnd();
  assert.equal(document.querySelectorAll(".task-list tr").length, 600);
});
