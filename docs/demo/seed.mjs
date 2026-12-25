// Writes the demo library into a fresh store: rows in the form the app itself stores.
import { createHash } from "node:crypto";
import { closeSync, ftruncateSync, mkdirSync, openSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { EPISODES, MEDIA_PATHS, TITLES, posterFile } from "./library.mjs";
import { bytesOf, code, releaseName } from "./releases.mjs";

/** Where a page finds the posters: a page shows no picture from another address without HTTPS. */
export const POSTERS_URL = "https://raw.githubusercontent.com/delicatematter/bowerbird/main/docs/demo/posters/";
const DAY = 86_400_000;
/** Activity shows how each Title of the last days came in. */
const RECENT = 15;
const now = Date.now();
const iso = (time) => new Date(time).toISOString().replace(/\.\d+Z/, "Z");
const day = (time) => iso(time).slice(0, 10);

const DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
let made = 0;
/** An id made at `time`: 8 digits of milliseconds, then 9 that never repeat. */
function id(entity, time = now - 40 * DAY) {
  const digits = (value, length) => {
    let out = "";
    for (let left = BigInt(Math.round(value)); out.length < length; left /= 62n) out = DIGITS[Number(left % 62n)] + out;
    return out;
  };
  return `${entity}_${digits(time, 8)}${digits(++made, 9)}`;
}

const tagsOf = (title) => {
  const tags = [title.kind, `${Math.floor(title.year / 10) * 10}s`, title.genre.toLowerCase().replace(/ /g, "-"), title.media_path === "anime" ? "japanese" : "english"];
  if (title.media_path === "kids") tags.push("kids");
  return { ...Object.fromEntries(tags.map((tag) => [tag, "classifier"])), ...(title.media_path === "anime" ? { anime: "added" } : {}) };
};

export const configOf = (library) => ({
  media_paths: MEDIA_PATHS.map((path) => ({ ...path, path: join(library, path.id), download_folder: join(library, "downloads", path.id) })),
});

/** `library`: where the Media paths are. `lacking`: Titles, or one episode of one, that have no file here. */
export function seed(database, library, lacking = {}) {
  const db = new DatabaseSync(database);
  db.exec("BEGIN");
  const insert = (table, ...values) => db.prepare(`INSERT INTO ${table} VALUES (${values.map(() => "?").join(", ")})`).run(...values.map((value) => (value !== null && typeof value === "object" ? JSON.stringify(value) : value)));
  for (const path of MEDIA_PATHS) mkdirSync(join(library, "downloads", path.id), { recursive: true });

  /** The Job that brought a Title in: its last season for a show, its file for a film. */
  function addJob(title, titleId, wantId, held, ended) {
    const season = held.at(-1).season;
    const parts = held.filter((part) => part.season === season);
    const name = releaseName(title, title.file, season ? code(season) : title.year);
    const hash = createHash("sha1").update(name).digest("hex");
    const jobId = id("job", ended - 2_400_000);
    const release = { id: id("release", ended), indexer_id: TITLES.indexOf(title) % 3 ? "tin-harbour" : "lamp-room", name, link: `magnet:?xt=urn:btih:${hash}`, bytes: bytesOf(title.file, title.minutes) * parts.length, seeders: 64, peers: 70, published_at: iso(ended - 9_000_000), ids: { tmdb_id: null, imdb_id: null, tvdb_id: null }, info_url: null, info_hash: hash };
    insert("job", jobId, titleId, { id: jobId, title_id: titleId, want_id: wantId, stage: "place", state: "succeeded", release, offered: [], take: null, client_download_id: hash, grabbed_at: iso(ended - 2_300_000), seeding_since: null, placed: true, searches: 1, started_at: iso(ended - 2_400_000), updated_at: iso(ended), choose_at: null, replaced: [], replaced_files: [], alternatives: [] });
    for (const part of parts) insert("job_part", jobId, part.id);
  }

  const seeded = [];
  TITLES.forEach((title, at) => {
    const arrived = now - title.added_days_ago * DAY;
    const titleId = id("title", arrived);
    const film = title.kind === "film";
    const upcoming = title.state === "unreleased";
    insert("title", titleId, {
      id: titleId, kind: title.kind, name: title.name, year: title.year,
      ids: { tmdb_id: 9_900_000 + at, imdb_id: `tt99${String(at).padStart(5, "0")}`, tvdb_id: film ? null : 9_900_000 + at },
      poster: POSTERS_URL + posterFile(title), aliases: [], show_type: film ? null : title.genre === "Documentary" ? "documentary" : "scripted",
      status: film ? null : title.airing ? "continuing" : "ended", profile_id: title.profile, never_upgrade: !!title.locked, picked_media_path_id: null,
      removed_at: null, needs_pick: false, metadata_at: iso(now - DAY), tags: tagsOf(title), genre: title.genre, rating: title.rating,
    });
    const lacks = lacking[title.name];
    const wanted = title.state !== "available" || lacks !== undefined;
    const wantId = id("want", arrived);
    insert("want", wantId, titleId, { id: wantId, title_id: titleId, selection: "all", specials: false, future: !!title.airing, matched_at: iso(arrived), kept_at: null, added_at: iso(arrived), done_at: wanted ? null : iso(arrived) });

    const parts = film ? [{}] : title.seasons.flatMap((count, season) => Array.from({ length: count }, (_, number) => ({ season: season + 1, number: number + 1, count, last: season + 1 === title.seasons.length })));
    const saved = [];
    parts.forEach(({ season, number, count, last }, index) => {
      const soon = title.airing && last ? number - Math.ceil(count * 0.6) : 0;
      const out = film ? new Date(`${title.year}-05-14`).getTime() : title.airing && last ? now + (soon - 0.5) * 7 * DAY : new Date(`${title.year + season - 1}-02-03`).getTime() + number * 7 * DAY;
      const later = upcoming || (!film && out > now);
      const partId = id("part", arrived);
      const state = later ? "unreleased" : wanted && (!Array.isArray(lacks) || (lacks[0] === season && lacks[1] === number)) ? "missing" : "available";
      const date = upcoming ? day(now + 49 * DAY) : day(out);
      insert("part", partId, titleId, {
        id: partId, title_id: titleId, state, season: season ?? null, number: number ?? null, name: film ? null : EPISODES[(at * 5 + index) % EPISODES.length],
        release_dates: { cinema: film ? date : null, digital: film ? date : null, physical: null, air: film ? null : date }, absolute: title.media_path === "anime" && !film ? index + 1 : null,
        searched_at: null, running_minutes: title.minutes, download: null, unlisted_kept: false, listed: true, dropped: false, asked: state === "missing", picked: false,
      });
      saved.push({ id: partId, season, number, state });
      if (state !== "available") return;

      // No two files are the same size: each is within a tenth of its Title's rate.
      const bytes = Math.round(bytesOf(title.file, title.minutes) * (0.92 + ((at * 7 + index * 13) % 17) / 100));
      const name = releaseName(title, title.file, film ? title.year : code(season, number));
      const folder = `${title.name.replaceAll(":", "")} (${title.year})`;
      const path = film ? `${folder}/${name}.mkv` : `${folder}/Season ${String(season).padStart(2, "0")}/${name}.mkv`;
      const added = arrived + (index - parts.length) * 1000;
      const fileId = id("media_file", added);
      const [width, height] = { "2160p": [3840, 1608], "1080p": [1920, 1080], "720p": [1280, 720] }[title.file.resolution];
      const quality = { source: title.file.source, resolution: title.file.resolution, modifier: title.file.modifier ?? null, codec: title.file.codec, hdr: title.file.hdr ?? null, audio: title.file.audio, size: null };
      insert("media_file", fileId, partId, title.media_path, path, {
        id: fileId, part_id: partId, media_path_id: title.media_path, path, bytes, quality, revision: { version: 1, repack: false }, unchecked: null, added_at: iso(added), piece: null,
        running_seconds: title.minutes * 60 + ((index * 17) % 50), width, height, release_name: name, indexer_id: at % 3 ? "tin-harbour" : "lamp-room", grabbed_at: iso(added - 2_400_000),
        tracks: {
          video: { codec: title.file.codec, bit_depth: title.file.hdr ? 10 : 8, frame_rate: 23976 },
          audio: [{ codec: title.file.audio, channels: title.file.audio === "aac" ? 2 : title.file.audio === "truehd" ? 8 : 6, language: title.media_path === "anime" ? "ja" : "en", default: true }],
          subtitles: [{ format: "srt", language: "en" }, { format: "srt", language: "es" }, { format: "srt", language: "fr" }],
        },
        headers_read: { version: "demo", color_stated: true },
      });
      const file = join(library, title.media_path, path);
      mkdirSync(dirname(file), { recursive: true });
      const open = openSync(file, "w");
      ftruncateSync(open, bytes);
      closeSync(open);
    });
    const held = saved.filter(({ state }) => state === "available");
    if (title.added_days_ago < RECENT && held.length) addJob(title, titleId, wantId, held, arrived);
    seeded.push({ ...title, at, id: titleId, wantId, parts: saved, arrived });
  });
  for (const path of MEDIA_PATHS) insert("library_last_scan", path.id, { at: iso(now - 7_200_000), adopted: 0, known: 0, unmatched: 0, gone: 0, seconds: 2.4, path: join(library, path.id) });
  // The first Event kept: Activity says since when.
  db.prepare("INSERT INTO event VALUES (?, 0, ?, 'user_added', ?)").run(id("event", now - 120 * DAY), iso(now - 120 * DAY), JSON.stringify({ name: "user_added", by: "setup", user_id: id("user", now - 120 * DAY), user: "Robin", display_name: "Robin" }));
  // Compared since before the stand-ins' grabs: an earlier grab is no row in Compare.
  for (const source of ["radarr", "sonarr"]) insert("compare_from", source, iso(now - DAY));
  // No Schedule of its own runs while the pictures are taken.
  db.prepare("UPDATE schedule SET body = json_set(body, '$.next_run_at', ?) WHERE json_extract(body, '$.next_run_at') IS NOT NULL").run(iso(now + 5 * 3_600_000));
  db.exec("INSERT OR IGNORE INTO onboarding_skipped VALUES (1)");
  db.exec("COMMIT");
  db.close();
  return seeded;
}

export function writeConfig(state, library, trackers) {
  const put = (path, value) => {
    mkdirSync(dirname(join(state, path)), { recursive: true });
    writeFileSync(join(state, path), JSON.stringify(value, null, 2));
  };
  put("config/library/library.yaml", configOf(library));
  for (const [name, tracker] of Object.entries(trackers)) put(`config/trackers/${name}.yaml`, tracker);
}
