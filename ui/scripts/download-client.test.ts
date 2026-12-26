import assert from "node:assert/strict";
import { test } from "node:test";
import { pickedOnly } from "../src/download-client.ts";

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
