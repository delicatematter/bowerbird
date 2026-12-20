// pnpm test
// #2936: a Schedule that follows its feature (`follows`) has its switch drawn but not changeable.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");

const schedule = (name: string, on: boolean, follows = false) => ({
  id: `schedule_${name}`,
  name,
  description: `What ${name} does.`,
  on,
  follows,
  when: "1d",
  next_run_at: on ? new Date(Date.now() + 3_600_000).toISOString() : null,
  running_since: null,
  runs: [],
});

async function page(on: boolean) {
  const answers = {
    schedule_list: {
      schedules: [schedule("feed_poll", true), schedule("pruning", true), schedule("watch_sync", on, true), schedule("certificate", on, true)],
    },
  };
  return mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", answers);
}

const switchOf = (shown: Awaited<ReturnType<typeof page>>, name: string) =>
  shown.find(name, "code").closest("tr")?.querySelector<HTMLButtonElement>("[role=switch]");

// Mutation: the Row ignores `follows`: the certificate switch is enabled.
for (const on of [true, false]) {
  test(`certificate and watch_sync switches are disabled and read ${on ? "on" : "off"}`, async () => {
    const shown = await page(on);
    for (const name of ["certificate", "watch_sync"]) {
      const button = switchOf(shown, name);
      assert.equal(button?.disabled, true, `${name} cannot be changed`);
      assert.equal(button?.getAttribute("aria-checked"), String(on), `${name} shows its feature`);
    }
    for (const name of ["feed_poll", "pruning"]) {
      assert.equal(switchOf(shown, name)?.disabled, false, `${name} can be changed`);
    }
  });
}
