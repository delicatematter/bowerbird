// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { eventList } from "../src/event-list.ts";

const of = (...ids: number[]) => ids.map((id) => ({ id: String(id) }));

test("the events tab counts every event once: arrived, read and still unread", () => {
  const first = { items: of(4, 3), total: 4 };
  const older = { events: of(5, 4, 3, 2), left: 1 };
  const cases: [string, Parameters<typeof eventList<{ id: string }>>, string, number][] = [
    ["none arrived", [[], first], "43", 4],
    ["two arrived", [of(6, 5), first], "6543", 6],
    ["read again, with one that had arrived", [of(6, 5), { items: of(5, 4), total: 5 }], "654", 6],
    ["read again, with more arrived than it holds", [of(6, 5, 4, 3), { items: of(6, 5), total: 6 }], "6543", 6],
    ["older ones read after one arrived", [of(6, 5), first, older], "65432", 6],
  ];
  for (const [name, given, rows, total] of cases) {
    const list = eventList(...given);
    assert.equal(list.events.map((event) => event.id).join(""), rows, name);
    assert.equal(list.total, total, name);
  }
});
