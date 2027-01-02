import assert from "node:assert/strict";
import { test } from "node:test";
import { pickedOnly, switchWords } from "../src/download-client.ts";

const qbittorrent = { "qbittorrent.url": "http://one:8080", "qbittorrent.password": "qbittorrent.password" };
const transmission = { "transmission.url": "http://two:9091", "transmission.password": "transmission.password" };
const secrets = { "qbittorrent.password": "a", "transmission.password": "b" };

test("only the picked client's edits are saved", () => {
  const typed = { "downloads.stuck_after": "3d", ...qbittorrent, ...transmission };
  assert.deepEqual(pickedOnly({})({ ...typed, "downloads.client": "transmission" }, secrets), {
    settings: { "downloads.stuck_after": "3d", "downloads.client": "transmission", ...transmission },
    secrets: { "transmission.password": "b" },
  });
  // Picked back to the saved one, the choice is no edit.
  assert.deepEqual(pickedOnly({})(typed, secrets), { settings: { "downloads.stuck_after": "3d", ...qbittorrent }, secrets: { "qbittorrent.password": "a" } });
});

test("a secret both clients name is kept", () => {
  const saved = { qbittorrent: { password: "shared" }, transmission: { password: "shared" } };
  assert.deepEqual(pickedOnly(saved)({}, { shared: "a" }).secrets, { shared: "a" });
});

test("the question is a switch or a change of address", () => {
  const saved = { downloads: { client: "qbittorrent" }, qbittorrent: { url: "http://one:8080" } };
  const action = (of: unknown, edits: Record<string, unknown>) => switchWords(of, edits, 1).action;
  assert.equal(action(saved, { "downloads.client": "deluge", "deluge.url": "http://two:8112" }), "Switch");
  assert.equal(action(saved, { "qbittorrent.url": "http://two:8080" }), "Change");
  // Deluge was saved with no address before, so they are still in qBittorrent.
  assert.equal(action({ downloads: { client: "deluge" } }, { "deluge.url": "http://two:8112" }), "Switch");
});
