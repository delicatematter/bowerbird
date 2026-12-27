import assert from "node:assert/strict";
import { test } from "node:test";
import { pickedOnly, switchWords } from "../src/download-client.ts";
import type { ClientLeft } from "../src/types.ts";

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

test("the question names each client left, what it loses and what stays", () => {
  const saved = { downloads: { client: "qbittorrent" }, qbittorrent: { url: "http://one:8080" } };
  const deluge = { "downloads.client": "deluge", "deluge.url": "http://two:8112" };
  const left = (removed: number, stays: number, client: ClientLeft["client"] = "qbittorrent", finished = 0) => ({ client, address: "http://one:8080", removed, stays, finished });
  const text = (edits: Record<string, unknown>, all: ClientLeft[], shadow = false) => switchWords(saved, edits, all, shadow).text;
  const lost = "1 download in progress is lost: Bowerbird permanently removes it and its files from qBittorrent.";
  const stay = "2 downloads in progress stay in qBittorrent, because Bowerbird cannot remove them. Remove them there.";
  const ends = "Bowerbird no longer removes the finished downloads in qBittorrent.";
  assert.equal(text(deluge, [left(1, 0)]), `${lost} Bowerbird queues it again in Deluge. ${ends}`);
  assert.equal(text(deluge, [left(0, 2)]), `${stay} Bowerbird queues them again in Deluge. ${ends}`);
  assert.equal(text(deluge, [left(1, 2)]), `${lost} ${stay} Bowerbird queues them again in Deluge. ${ends}`);
  assert.equal(text(deluge, [left(1, 0)], true), `${lost} In Shadow, Bowerbird does not queue it again. ${ends}`);
  const elsewhere = "3 downloads in progress are lost: Bowerbird permanently removes them and their files from Transmission.";
  assert.equal(text(deluge, [left(1, 0), left(3, 0, "transmission")]), `${lost} ${elsewhere} Bowerbird queues them again in Deluge. ${ends} ${ends.replace("qBittorrent", "Transmission")}`);
  const unplaced = "1 finished download not in the Library yet stays in qBittorrent.";
  assert.equal(text(deluge, [left(0, 0, "qbittorrent", 1)]), `${unplaced} Bowerbird queues it again in Deluge. ${ends}`);
  assert.equal(switchWords(saved, deluge, [left(0, 2)], false).harmless, true);
  assert.equal(switchWords(saved, deluge, [left(1, 2)], false).harmless, false);
  const moved = switchWords(saved, { "qbittorrent.url": "http://two:8080" }, [left(1, 0)], false);
  assert.equal(moved.text, "1 download in progress is lost: Bowerbird permanently removes it and its files from http://one:8080. Bowerbird queues it again at http://two:8080. Bowerbird no longer removes the finished downloads at http://one:8080.");
  assert.equal(moved.action, "Change");
  const silent = switchWords(saved, { "qbittorrent.url": "http://two:8080" }, [left(0, 1)], false).text;
  assert.match(silent, /Remove it there, unless it is the same qBittorrent at a new address\./);
  // Deluge was saved with no address before, so they are still in qBittorrent.
  const waited = switchWords({ downloads: { client: "deluge" } }, { "deluge.url": "http://two:8112" }, [left(1, 0)], false);
  assert.equal(waited.text, `${lost} Bowerbird queues it again in Deluge. ${ends}`);
  assert.equal(waited.action, "Switch");
});
