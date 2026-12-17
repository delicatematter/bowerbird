// pnpm test
// #1882: No match is the metadata source's, Not found a media file's. #1892, #2225: each source has one name on
// Settings > Metadata and under search results; Change match marks the current match.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: ComponentType<{ page: string; user: User; onChanged: () => void }> }>(
  "pages/Settings.tsx",
);
const { MetadataLine } = await load<{ MetadataLine: ComponentType }>("attribution.tsx");
const { Candidates } = await load<{ Candidates: ComponentType<Record<string, unknown>> }>("pick.tsx");

const TITLE_ID = "title_velvetcauseway00";
const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, kind: "film", name: "Velvet Causeway", needs_pick: false,
  never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2018,
};
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2018-01-01", queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null, shadowed: false, state: "available", title_id: TITLE_ID,
};
const file = (not_found: boolean) => ({
  added_at: "2026-12-14T10:00:00Z", bytes: 4_000_000_000, id: "media_file_one", media_path_id: "movies", not_found, part_id: "part_film",
  path: "Velvet Causeway (2018)/Velvet Causeway (2018).mkv", piece: null, quality: { resolution: "1080p", source: "web_dl", modifier: null },
  revision: { version: 1, repack: false }, unchecked: null,
});
const titleGet = (not_found: number) => ({
  ...counts, bytes: 4_000_000_000, downloads: [], file_gone: [], held: true, jobs: [], media_files: [file(not_found > 0)], not_found,
  resolution: "1080p", seasons: [{ ...counts, bytes: 0, parts: [part], parts_total: 1, season: null }], title, unchecked: null, upgrades: [],
  upgrading: false, want: null,
});
const attempt = {
  attempted_at: "2026-12-14T10:00:00Z", attempts: 1, candidates: [], file: null, kind: "film", name: "Velvet Causeway", not_found: true,
  reason: "nothing fits", title_id: TITLE_ID, want_id: null, year: 2018,
};
const titlePage = (not_found: number, attempts: object[]) =>
  mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(not_found),
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: attempts, total: attempts.length, next_offset: null },
  });

// Mutation: the Title page's no-match pill labeled "Not found" again: both assertions fail.
test("a Title the metadata source has no match for reads No match, never Not found", async () => {
  const page = await titlePage(0, [attempt]);
  assert.match(page.text(), /No match/);
  assert.doesNotMatch(page.text(), /Not found/);
});

// Mutation: the file row's `NOT_FOUND` swapped for `NO_MATCH_LABEL`: both assertions fail.
test("a media file a scan could not find reads Not found on its Title", async () => {
  const page = await titlePage(1, []);
  assert.match(page.text(), /Not found/);
  assert.doesNotMatch(page.text(), /No match/);
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;
const METADATA = field("metadata", "group", {
  fields: [
    field("metadata.films", "choice", { choices: ["radarr_metadata", "tmdb"], default: "radarr_metadata" }),
    field("metadata.shows", "choice", { choices: ["skyhook", "tmdb", "relay"], default: "skyhook" }),
  ],
});
const settingsAnswers = (shows: string, shows_source: string) => ({
  settings_get: { fields: [METADATA], values: { metadata: { films: "radarr_metadata", shows } }, origins: {}, restarting: false },
  system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z", films_source: "radarr_metadata", shows_source },
  relay_about: { upstreams: [] },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
});
const answers = settingsAnswers("skyhook", "skyhook");
const user = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const metadataPage = (given: ReturnType<typeof settingsAnswers>) =>
  mount(() => createElement(SettingsSubpage, { page: "metadata", user, onChanged: () => {} }), "/settings/metadata", given);

// Mutation: `METADATA_SOURCE_LABEL.skyhook` back to "TheTVDB", or `Source` naming films "Radarr metadata": a
// select and its summary differ.
test("Settings > Metadata names each source the same in its summary, its select and under search results", async () => {
  const settings = await metadataPage(answers);
  const chosen = (key: string) => settings.find<HTMLSelectElement>(key, "select").selectedOptions[0]?.textContent;
  const shows = settings.find("Shows", "dt").nextElementSibling?.textContent;
  const films = settings.find("Films", "dt").nextElementSibling?.textContent;
  assert.equal(shows, "Skyhook (TheTVDB)");
  assert.equal(chosen("metadata.shows"), shows);
  assert.equal(chosen("metadata.films"), films);
  const line = await mount(MetadataLine, "/", answers);
  assert.ok(line.text().includes(`Films: ${films} · Shows: ${shows}`), line.text());
});

// #2225. Mutation: `METADATA_SOURCE_LABEL.skyhook` back to "TheTVDB" fails the select; `useSources` reading the
// setting rather than `shows_source` fails the keyed summary; `sourceWords` dropping the upstream fails the relay.
test("Skyhook and TheTVDB read apart, the summary names the one asked, and a relay names what it passes", async () => {
  const w = await import("../src/words.ts");
  const showsField = METADATA.fields[1];
  assert.notEqual(w.choiceWords("skyhook", showsField), w.METADATA_SOURCE_LABEL.tvdb);

  const keyed = await metadataPage(settingsAnswers("skyhook", "tvdb"));
  assert.equal(keyed.find<HTMLSelectElement>("metadata.shows", "select").selectedOptions[0]?.textContent, "Skyhook (TheTVDB)");
  assert.equal(keyed.find("Shows", "dt").nextElementSibling?.textContent, "TheTVDB");

  const relayed = await metadataPage(settingsAnswers("relay", "relay"));
  assert.equal(relayed.find<HTMLSelectElement>("metadata.shows", "select").selectedOptions[0]?.textContent, "Relay (TheTVDB)");
  assert.equal(relayed.find("Shows", "dt").nextElementSibling?.textContent, "Relay (TheTVDB)");
  assert.equal(w.sourceWords("relay", "films"), "Relay (TMDB)");
});

const entry = (name: string, tmdb_id: number) => ({
  kind: "film", name, year: 2018, ids: { tmdb_id, imdb_id: null, tvdb_id: null }, poster: null, original_name: null, overview: null,
});

// #1892. Mutation: `current` left out of `Candidates`: the Title's own entry reads Already wanted and can be picked.
test("Change match marks the Title's own entry Current match, and every other entry can be picked", async () => {
  const picked: string[] = [];
  const found = [
    { title: entry("Velvet Causeway", 1), known: { title_id: TITLE_ID, want_id: "want_velvet", removed: false } },
    { title: entry("Velvet Causeway Redux", 2), known: null },
  ];
  const onPick = (one: { name: string }) => picked.push(one.name);
  const page = await mount(() => createElement(Candidates, { found, onPick, matchedTitleId: TITLE_ID }), "/", {});
  const [own, other] = page.findAll((element) => element.matches("li.candidate"));
  assert.match(words(own!), /Current match$/);
  assert.doesNotMatch(words(own!), /Already wanted/);
  assert.equal(own!.querySelector("button")?.hasAttribute("disabled"), true);
  await page.click(other!.querySelector("button")!);
  assert.deepEqual(picked, ["Velvet Causeway Redux"]);
});
