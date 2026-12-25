// pnpm check
// settings_save answers a refusal as a normal answer: no writer may take it for a save.
import assert from "node:assert/strict";
import { test } from "node:test";
import { atFields, refusedFields, saveSettings } from "../src/settings-save.ts";

const answer = (status: number, body: unknown) => {
  globalThis.localStorage = { getItem: () => null } as unknown as Storage;
  globalThis.fetch = async () => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
};

test("a refused save throws, with each value it refused", async () => {
  const errors = [
    { kind: "library", id: "library", field: "media_paths.films.path", message: "no such folder" },
    { kind: null, id: null, field: "pruning.keep_jobs", message: "a length of time" },
  ];
  answer(200, { errors });
  let shown: unknown;
  await assert.rejects(saveSettings({}).catch(atFields((refused) => (shown = refused))), /no such folder; a length of time/);
  assert.deepEqual(shown, errors);
});

test("a save that failed another way refuses no field", async () => {
  answer(409, { error: { kind: "conflict", message: "the Library is being searched" } });
  await assert.rejects(saveSettings({}), (thrown) => refusedFields(thrown).length === 0);
});

test("a save that worked answers what it wrote", async () => {
  answer(200, { errors: [], settings: ["pruning.keep_jobs"] });
  assert.deepEqual((await saveSettings({})).settings, ["pruning.keep_jobs"]);
});

test("saves go one at a time, and one that failed holds up none after it", async () => {
  answer(200, { errors: [] });
  const answers: ((status: number) => void)[] = [];
  globalThis.fetch = () =>
    new Promise((done) => answers.push((status) => done(new Response(JSON.stringify(status === 200 ? { errors: [] } : { error: { kind: "conflict", message: "taken" } }), { status, headers: { "content-type": "application/json" } }))));
  const turn = () => new Promise((done) => setImmediate(done));
  const [first, second] = [saveSettings({}), saveSettings({})];
  const refused = assert.rejects(first, /taken/);
  await turn();
  assert.equal(answers.length, 1, "the second waits for the first's answer");
  answers[0]!(409);
  await refused;
  await turn();
  assert.equal(answers.length, 2, "then it goes");
  answers[1]!(200);
  await second;
});
