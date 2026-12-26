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

test("a Secret both clients name is kept", () => {
  const saved = { qbittorrent: { password: "shared" }, transmission: { password: "shared" } };
  assert.deepEqual(pickedOnly(saved)({}, { shared: "a" }).secrets, { shared: "a" });
});

test("the question names what is left and what takes over", () => {
  const saved = { downloads: { client: "qbittorrent" }, qbittorrent: { url: "http://one:8080" } };
  const text = (edits: Record<string, unknown>, count = 2) => switchWords(saved, edits, count).text;
  const deluge = { "downloads.client": "deluge", "deluge.url": "http://two:8112" };
  assert.equal(text(deluge), "2 downloads in progress are lost in qBittorrent. Bowerbird queues them again in Deluge.");
  assert.equal(text(deluge, 1), "1 download in progress is lost in qBittorrent. Bowerbird queues it again in Deluge.");
  assert.equal(text({ "qbittorrent.url": "http://two:8080" }), "2 downloads in progress are lost at http://one:8080. Bowerbird queues them again at http://two:8080.");
  const waits = "2 downloads in progress are lost in qBittorrent. Bowerbird queues them again once a download client is set.";
  assert.equal(text({ "downloads.client": "deluge" }), waits);
});
