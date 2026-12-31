// Which download client is chosen. Kept apart from the pages so node --test can import it.
import { at } from "./tree.ts";
import type { SettingsDraft } from "./draft.ts";
import type { ClientLeft, DownloadClientKind, GivenSecret } from "./types";
import type { Confirm } from "./confirm";

export const CLIENT_KEY = "downloads.client";

/** Each client's settings section has its kind's name. */
export const CLIENT_NAMES: Record<DownloadClientKind, string> = { qbittorrent: "qBittorrent", transmission: "Transmission", deluge: "Deluge", rtorrent: "rTorrent" };

export const isClient = (section: string): section is DownloadClientKind => Object.hasOwn(CLIENT_NAMES, section);

/** The client in `values`, or in `edits` where one is picked there. */
export function clientIn(values: unknown, edits: Record<string, unknown> = {}): DownloadClientKind {
  const kind = CLIENT_KEY in edits ? edits[CLIENT_KEY] : at(values, CLIENT_KEY);
  return typeof kind === "string" && isClient(kind) ? kind : "qbittorrent";
}

/** Whether `key` is the choice of a client or a setting of one. */
export const isClientKey = (key: string) => key === CLIENT_KEY || isClient(key.split(".")[0] ?? "");

/** The edits without what was typed for a client that is not the one picked. `saved`: the settings as saved. */
export const pickedOnly = (saved: unknown) => (settings: SettingsDraft, secrets: Record<string, GivenSecret>) => {
  const picked = clientIn(saved, settings);
  const others = Object.keys(CLIENT_NAMES).filter((kind) => kind !== picked);
  const secretsOf = (kind: string) => ["password", "api_key"].map((name) => `${kind}.${name}`).map((key) => settings[key] ?? at(saved, key) ?? key);
  const dropped = others.flatMap(secretsOf).filter((name) => !secretsOf(picked).includes(name));
  return {
    settings: Object.fromEntries(Object.entries(settings).filter(([key]) => !others.includes(key.split(".")[0] ?? ""))),
    secrets: Object.fromEntries(Object.entries(secrets).filter(([name]) => !dropped.includes(name))),
  };
};

/** What a save asks first when downloads are in progress in another client than the one it chooses, or at another address. */
export function switchWords(saved: unknown, edits: SettingsDraft, left: ClientLeft[], shadow: boolean): Confirm {
  const to = clientIn(saved, edits);
  const url = `${to}.url`;
  // The client saved now can be another again: one saved with no address left them where they were.
  const moved = left.every(({ client }) => client === to);
  const placeOf = ({ client, address }: ClientLeft) => (client === to ? `at ${address}` : `in ${CLIENT_NAMES[client]}`);
  const lines = left.flatMap((one) => {
    const { client, address, removed, stays, finished } = one;
    const old = client === to ? address : CLIENT_NAMES[client];
    const where = placeOf(one);
    const lost = removed === 1 ? `1 download in progress is lost: Bowerbird permanently removes it and its files from ${old}.` : `${removed} downloads in progress are lost: Bowerbird permanently removes them and their files from ${old}.`;
    const same = moved ? `Remove ${them(stays)} there, unless it is the same ${CLIENT_NAMES[to]} at a new address.` : `Remove ${them(stays)} there.`;
    const stay = `${stays === 1 ? "1 download in progress stays" : `${stays} downloads in progress stay`} ${where}, because Bowerbird cannot remove ${them(stays)}. ${same}`;
    const unplaced = finished === 1 ? `1 finished download not in the library yet stays ${where}.` : `${finished} finished downloads not in the library yet stay ${where}.`;
    return [...(removed > 0 ? [lost] : []), ...(stays > 0 ? [stay] : []), ...(finished > 0 ? [unplaced] : [])];
  });
  const count = left.reduce((sum, { removed, stays, finished }) => sum + removed + stays + finished, 0);
  const ends = left.map((one) => `Bowerbird no longer removes the finished downloads ${placeOf(one)}.`);
  const next = moved ? `at ${String(url in edits ? edits[url] : at(saved, url))}` : `in ${CLIENT_NAMES[to]}`;
  return {
    ...(moved ? { title: `Change ${CLIENT_NAMES[to]}'s address?`, action: "Change" } : { title: `Switch to ${CLIENT_NAMES[to]}?`, action: "Switch" }),
    harmless: left.every(({ removed }) => removed === 0),
    text: [...lines, shadow ? `In shadow, Bowerbird does not queue ${them(count)} again.` : `Bowerbird queues ${them(count)} again ${next}.`, ...ends].join(" "),
  };
}

const them = (count: number) => (count === 1 ? "it" : "them");

/** What setup asks of a client: its address and its sign-in. One without API keys has no such field. */
export const signInKeys = (kind: DownloadClientKind) => ["url", "username", "password", "api_key"].map((name) => `${kind}.${name}`);
