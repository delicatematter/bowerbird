import assert from "node:assert/strict";
import { test } from "node:test";
import { PURGE_MS, round, RUN_MS } from "./rounds.ts";
import type { Answers } from "./answers.ts";

const START = Date.parse("2027-01-15T08:00:00Z");

function alarms() {
  const stored = new Map<string, unknown>();
  const kv = { get: (key: string) => stored.get(key), put: (key: string, value: number) => stored.set(key, value) };
  const did: string[] = [];
  const state = { now: START, pending: false, fails: false, alarm: 0 };
  const step = async (name: string) => {
    assert.equal(state.alarm, state.now + RUN_MS, `an alarm is set before the ${name}`);
    did.push(name);
    if (state.fails) throw new Error(name);
  };
  const answers = { purge: () => step("purge"), pending: () => state.pending } as unknown as Answers;
  const setAlarm = async (at: number) => {
    state.alarm = at;
  };
  const fire = async () => {
    await round(answers, kv, async () => ({ success: true }), () => step("run"), setAlarm, () => state.now);
    return state.alarm;
  };
  return { did, state, fire };
}

test("the feed run is hourly, and what it left to purge goes a minute later", async () => {
  const { did, state, fire } = alarms();

  state.pending = true;
  assert.equal(await fire(), START + PURGE_MS);
  state.now += PURGE_MS;
  state.pending = false;
  assert.equal(await fire(), START + RUN_MS);
  state.now = START + RUN_MS;
  await fire();

  assert.deepEqual(did, ["purge", "run", "purge", "purge", "run"]);
});

test("a purge and a run that fail leave the next alarm set", async (t) => {
  t.mock.method(console, "error", () => {});
  const { did, state, fire } = alarms();
  state.fails = true;

  assert.equal(await fire(), START + RUN_MS);
  assert.deepEqual(did, ["purge", "run"], "the run too");
});
