// Which download client is chosen. Kept apart from the pages so node --test can import it.
import { at } from "./tree.ts";
import type { SettingsDraft } from "./draft.ts";
import type { DownloadClientKind } from "./types";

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
export const pickedOnly = (saved: unknown) => (settings: SettingsDraft, secrets: Record<string, string>) => {
  const picked = clientIn(saved, settings);
  const others = Object.keys(CLIENT_NAMES).filter((kind) => kind !== picked);
  const secretsOf = (kind: string) => ["password", "api_key"].map((name) => `${kind}.${name}`).map((key) => settings[key] ?? at(saved, key) ?? key);
  const dropped = others.flatMap(secretsOf).filter((name) => !secretsOf(picked).includes(name));
  return {
    settings: Object.fromEntries(Object.entries(settings).filter(([key]) => !others.includes(key.split(".")[0] ?? ""))),
    secrets: Object.fromEntries(Object.entries(secrets).filter(([name]) => !dropped.includes(name))),
  };
};

/** What a save asks first when it leaves `count` downloads in progress in the client saved, or at its old address. */
export function switchWords(saved: unknown, edits: SettingsDraft, count: number): { title: string; text: string; action: string } {
  const [from, to] = [clientIn(saved), clientIn(saved, edits)];
  const urlOf = (kind: DownloadClientKind, edited: SettingsDraft) => {
    const url = `${kind}.url` in edited ? edited[`${kind}.url`] : at(saved, `${kind}.url`);
    return typeof url === "string" ? url : "";
  };
  const next = urlOf(to, edits);
  const [old, chosen] = from === to ? [`at ${urlOf(from, {})}`, `at ${next}`] : [`in ${CLIENT_NAMES[from]}`, `in ${CLIENT_NAMES[to]}`];
  const [are, them] = count === 1 ? ["1 download in progress is", "it"] : [`${count} downloads in progress are`, "them"];
  return {
    ...(from === to ? { title: `Change ${CLIENT_NAMES[to]}'s address?`, action: "Change" } : { title: `Switch to ${CLIENT_NAMES[to]}?`, action: "Switch" }),
    text: `${are} lost ${old}. Bowerbird queues ${them} again ${next ? chosen : "once a download client is set"}.`,
  };
}

/** What setup asks of a client: its address and its sign-in. One without API keys has no such field. */
export const signInKeys = (kind: DownloadClientKind) => ["url", "username", "password", "api_key"].map((name) => `${kind}.${name}`);
