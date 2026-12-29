// Stand-ins for what Bowerbird talks to, on this machine only: a download client, two Trackers, a Radarr, a Sonarr and what takes a webhook.
// They answer in the form of the real ones, about the made-up Titles.
import { createHash } from "node:crypto";
import { closeSync, ftruncateSync, mkdirSync, openSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { TITLES } from "../demo/library.mjs";
import { bytesOf, code, dotted, releaseName } from "../demo/releases.mjs";

const HOUR = 3_600_000;
const now = Date.now();
const iso = (time) => new Date(time).toISOString().replace(/\.\d+Z/, "Z");
const hashOf = (name) => createHash("sha1").update(name).digest("hex");
const of = (name) => TITLES.find((title) => title.name === name);

const uhd = (gb_per_hour, hdr = "dolby_vision_hdr10") => ({ resolution: "2160p", source: "web_dl", gb_per_hour, codec: "h265", hdr, audio: "eac3" });
const hd = (gb_per_hour) => ({ resolution: "1080p", source: "web_dl", gb_per_hour, codec: "h264", audio: "eac3" });
const remux = (gb_per_hour) => ({ resolution: "2160p", source: "blu_ray", modifier: "remux", gb_per_hour, codec: "h265", hdr: "dolby_vision_hdr10", audio: "truehd" });
const hdtv = (gb_per_hour) => ({ resolution: "720p", source: "tv", gb_per_hour, codec: "h264", audio: "aac" });

/** What each Tracker lists: a Title, a file, its group, its seeders, its age in hours, and the season it is a pack of or [season, episode]. */
const LISTED = {
  "tin-harbour": [
    ["Mild", uhd(9.3), "KITE", 412, 5],
    ["Mild", hd(4.1), "FERN", 208, 6],
    ["Yellow Subcommittee", uhd(9.8), "KITE", 187, 9],
    ["Yellow Subcommittee", hd(3.6), "FERN", 96, 9],
    ["The Velvet Locksmith", uhd(9.1), "KITE", 301, 5],
    ["Red Dune Parallel", uhd(9.4), "KITE", 264, 9],
    ["Foxglove Protocol", uhd(8.9), "KITE", 190, 12],
    ["Low Orbit Diner", hdtv(1.9), "TINY", 45, 7, [3, 2]],
    ["Low Orbit Diner", hd(4.2), "FERN", 133, 6, [3, 2]],
    ["Bonnie Pinko", hdtv(0.4), "TINY", 21, 60],
    ["Good Morning, Stalin", hdtv(0.3), "TINY", 14, 90],
  ],
  "lamp-room": [
    ["The Velvet Locksmith", remux(41), "OWL", 33, 5],
    ["Red Dune Parallel", hd(5.1), "FERN", 120, 9],
    ["Tidewatch County", uhd(9.2), "KITE", 88, 3, [3, 8]],
    ["Halden & Crow", hd(4.4), "FERN", 54, 14, [3, 6]],
    ["The Glacier Clerk", uhd(9.1), "KITE", 71, 20],
    ["Mild", uhd(17.5, "hdr10"), "OWL", 77, 4],
    ["Yellow Subcommittee", uhd(14.2, "hdr10"), "OWL", 41, 8],
  ],
};

const listen = (answer) =>
  new Promise((done) => {
    const server = createServer((request, response) => {
      const url = new URL(request.url, "http://stand-in");
      let body = "";
      request.setEncoding("latin1");
      request.on("data", (part) => (body += part));
      request.on("end", () => {
        const given = answer(url, body, request);
        response.writeHead(given === undefined ? 404 : 200, { "content-type": typeof given === "string" ? "text/xml" : "application/json" });
        response.end(given === undefined ? "" : typeof given === "string" ? given : JSON.stringify(given));
      });
    });
    // A connection the app keeps is not closed under it.
    server.keepAliveTimeout = 600_000;
    server.listen(0, "127.0.0.1", () => done({ url: `http://127.0.0.1:${server.address().port}`, close: () => (server.closeAllConnections(), server.close()) }));
  });

function listing([name, file, group, seeders, hours, season]) {
  const title = of(name);
  const episodes = typeof season === "number" ? title.seasons[season - 1] : 1;
  const release = releaseName(title, file, season ? code(...[season].flat()) : title.year, group);
  return { title, release, bytes: bytesOf(file, title.minutes) * episodes, seeders, at: now - hours * HOUR };
}

const item = ({ title, release, bytes, seeders, at }) =>
  `<item><title>${release}</title><guid>https://tracker.example/${hashOf(release).slice(0, 8)}</guid><link>magnet:?xt=urn:btih:${hashOf(release)}</link><comments>https://tracker.example/${hashOf(release).slice(0, 8)}</comments><pubDate>${new Date(at).toUTCString().replace("GMT", "+0000")}</pubDate><size>${bytes}</size><category>${title.kind === "film" ? 2000 : 5000}</category><torznab:attr name="seeders" value="${seeders}"/><torznab:attr name="peers" value="${seeders + 12}"/><torznab:attr name="infohash" value="${hashOf(release)}"/></item>`;

function tracker(listed) {
  return listen((url) => {
    const asked = url.searchParams;
    if (asked.get("t") === "caps") return '<?xml version="1.0"?><caps><searching><search available="yes" supportedParams="q"/><tv-search available="yes" supportedParams="q,season,ep"/><movie-search available="yes" supportedParams="q"/></searching></caps>';
    // Its feed is empty, so nothing new starts while the pictures are taken.
    const plain = (name) => dotted(name).replace(/\./g, " ").toLowerCase();
    const words = plain(asked.get("q") ?? "");
    const found = words ? listed.map(listing).filter(({ title }) => words.startsWith(plain(title.name))) : [];
    return `<?xml version="1.0"?><rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel><title>Stand-in</title>${found.map(item).join("")}</channel></rss>`;
  });
}

/** Takes what it is sent and says it is as far along as library.json has it. */
function client(library) {
  const torrents = new Map();
  const known = Object.values(LISTED).flat().map(listing);
  return listen((url, body) => {
    if (!url.pathname.startsWith("/api/v2/")) return undefined;
    const call = url.pathname.slice("/api/v2/".length);
    if (call === "auth/login") return "Ok.";
    if (call === "app/version") return "v5.1.0";
    if (call === "app/webapiVersion") return "2.11.4";
    if (call === "app/preferences") return { save_path: join(library, "downloads"), temp_path_enabled: false };
    if (call === "torrents/categories") return {};
    if (call === "torrents/trackers") return [{ url: "https://tracker.example/announce", status: 2, msg: "", num_seeds: 40 }];
    if (call === "torrents/add") {
      const field = (name) => new RegExp(`name="${name}"\\r\\n(?:[^\\r]+\\r\\n)*\\r\\n([^\\r]*)`).exec(body)?.[1];
      const hash = /btih:([0-9a-f]{40})/i.exec(body)?.[1];
      const from = known.find(({ release }) => hashOf(release) === hash);
      if (from) torrents.set(hash, { ...from, category: field("category") ?? "", save_path: field("savepath") ?? "" });
      return "Ok.";
    }
    if (call === "torrents/files") {
      const one = torrents.get(url.searchParams.get("hash"));
      if (!one) return undefined;
      const count = one.title.kind === "film" ? 1 : one.title.seasons[0];
      return Array.from({ length: count }, (_, i) => ({ name: `${one.release}/${count > 1 ? one.release.replace("S01", code(1, i + 1)) : one.release}.mkv`, size: Math.round(one.bytes / count), progress: one.title.progress, priority: 1, index: i }));
    }
    if (call === "torrents/info") {
      const hashes = url.searchParams.get("hashes")?.split("|");
      return [...torrents].filter(([hash]) => !hashes || hashes.includes(hash)).map(([hash, one]) => {
        const done = one.title.progress;
        const left = Math.round(one.bytes * (1 - done));
        const speed = one.title.kind === "film" ? 38_400_000 : 21_700_000;
        return { hash, name: one.release, state: "downloading", progress: done, size: one.bytes, total_size: one.bytes, amount_left: left, dlspeed: speed, upspeed: 1_900_000, num_seeds: 48, num_leechs: 9, downloaded: one.bytes - left, uploaded: Math.round(one.bytes * 0.04), eta: Math.round(left / speed), ratio: 0.06, save_path: one.save_path, category: one.category, download_path: "" };
      });
    }
    return [];
  });
}

/** What Radarr and Sonarr took in the last days, for Compare: a Title, the file they took, and how many hours ago. */
export const THEIRS = [
  { title: "Tidewatch County", file: uhd(9.2), hours: 0.4, tracker: "The Lamp Room", group: "KITE", part: [3, 8] },
  { title: "The Velvet Locksmith", file: remux(41), hours: 0.9, tracker: "The Lamp Room", group: "OWL" },
  { title: "Low Orbit Diner", file: hdtv(1.9), hours: 1.6, tracker: "Tin Harbour", group: "TINY", part: [3, 2] },
  { title: "Foxglove Protocol", file: uhd(8.9), hours: 2.3, tracker: "Tin Harbour", group: "KITE" },
  { title: "Red Dune Parallel", file: hd(5.1), hours: 3.1, tracker: "The Lamp Room", group: "FERN" },
  { title: "Halden & Crow", file: hd(4.4), hours: 4.2, tracker: "The Lamp Room", group: "FERN", part: [3, 6] },
  { title: "The Glacier Clerk", file: uhd(9.1), hours: 5.5, tracker: "The Lamp Room", group: "KITE" },
];

/** What the Compare pictures' Library has no file for, so both sides choose: a Title, or its one episode. */
export const LACKING = Object.fromEntries(THEIRS.map(({ title, part }) => [title, part ?? true]));

function arr(name, library, plain, onDisk) {
  const film = name === "Radarr";
  const mine = TITLES.map((title, at) => ({ ...title, number: at + 1 })).filter((title) => (title.kind === "film") === film);
  const root = (title) => join(library, plain ? `${title.kind}s` : title.media_path);
  const folder = (title) => join(root(title), `${title.name} (${title.year})`);
  const file = (title) => title.file && { path: join(folder(title), `${releaseName(title, title.file)}.mkv`), size: bytesOf(title.file, title.minutes), qualityCutoffNotMet: false };
  const episodesOf = (title) => title.seasons.flatMap((count, season) => Array.from({ length: count }, (_, i) => ({ season: season + 1, number: i + 1, id: title.number * 1000 + season * 100 + i + 1 })));
  const episodeFile = (title, { season, number }) => ({ path: join(folder(title), `Season ${String(season).padStart(2, "0")}`, `${releaseName(title, title.file, code(season, number))}.mkv`), size: bytesOf(title.file, title.minutes) });
  if (onDisk)
    for (const title of mine.filter((title) => title.file))
      for (const { path, size } of film ? [file(title)] : episodesOf(title).map((episode) => episodeFile(title, episode))) {
        mkdirSync(dirname(path), { recursive: true });
        const open = openSync(path, "w");
        ftruncateSync(open, Math.round(size));
        closeSync(open);
      }
  return listen((url) => {
    const call = url.pathname.replace(/^\/api\/v3\//, "");
    if (call === "system/status") return { appName: name, version: film ? "5.14.0.9383" : "4.0.11.2680" };
    if (call === "tag") return [{ id: 1, label: "kids" }, { id: 2, label: "anime" }];
    if (call === "qualityprofile") return [{ id: 1, name: "HD-1080p", upgradeAllowed: true }, { id: 2, name: "Ultra-HD", upgradeAllowed: true }];
    const common = (title) => ({ id: title.number, title: title.name, year: title.year, imdbId: `tt99${String(title.number - 1).padStart(5, "0")}`, monitored: true, path: folder(title), rootFolderPath: root(title), qualityProfileId: title.profile.startsWith("2160p") ? 2 : 1, tags: title.media_path === "kids" ? [1] : title.media_path === "anime" ? [2] : [], added: iso(now - 90 * 24 * HOUR) });
    if (call === "movie") return mine.map((title) => ({ ...common(title), tmdbId: 9_900_000 + title.number - 1, movieFile: file(title) }));
    if (call === "series") return mine.map((title) => ({ ...common(title), tvdbId: 9_900_000 + title.number - 1, seriesType: title.media_path === "anime" ? "anime" : "standard", monitorNewItems: "all", status: title.airing ? "continuing" : "ended", seasons: title.seasons.map((_, i) => ({ seasonNumber: i + 1, monitored: true })), statistics: { episodeFileCount: title.file ? title.seasons.reduce((a, b) => a + b) : 0 } }));
    const asked = mine.find((title) => title.number === Number(url.searchParams.get("seriesId")));
    const episodes = asked ? episodesOf(asked) : [];
    if (call === "episode") return episodes.map(({ season, number, id }) => ({ id, seasonNumber: season, episodeNumber: number, monitored: true, hasFile: !!asked.file, episodeFileId: asked.file ? id : 0 }));
    if (call === "episodefile") return asked?.file ? episodes.map((episode) => ({ id: episode.id, ...episodeFile(asked, episode), qualityCutoffNotMet: false })) : [];
    if (call === "downloadclient") return [];
    if (call === "indexer") return [];
    if (call === "history/since") return THEIRS.filter(({ title }) => (of(title).kind === "film") === film).map((one, i) => {
      const title = mine.find(({ name }) => name === one.title);
      const release = releaseName(title, one.file, film ? title.year : code(...one.part), one.group);
      const about = film ? { movieId: title.number, movie: { id: title.number, title: title.name, year: title.year, tmdbId: 9_900_000 + title.number - 1 } } : { seriesId: title.number, series: { id: title.number, title: title.name, tvdbId: 9_900_000 + title.number - 1 }, episode: { seasonNumber: one.part[0], episodeNumber: one.part[1] } };
      return { id: 500 + i, ...about, sourceTitle: release, quality: { quality: { name: `${{ web_dl: "WEBDL", blu_ray: "Bluray", tv: "HDTV" }[one.file.source]}-${one.file.resolution}` }, revision: { version: 1, real: 0, isRepack: false } }, date: iso(now - one.hours * HOUR), downloadId: hashOf(release).toUpperCase(), eventType: "grabbed", data: { indexer: one.tracker, size: String(bytesOf(one.file, title.minutes)), guid: `https://tracker.example/${hashOf(release).slice(0, 8)}`, releaseSource: "Rss", protocol: "2" } };
    });
    return [];
  });
}

/** `only`: the Titles the Trackers list; all when left out. `plain`: Radarr and Sonarr have one root folder each. `onDisk`: their files are there. */
export async function startStandIns(library, { only, plain, onDisk } = {}) {
  const listed = (name) => LISTED[name].filter(([title]) => !only || title in only);
  const [qbittorrent, tin, lamp, radarr, sonarr, home] = await Promise.all([client(library), tracker(listed("tin-harbour")), tracker(listed("lamp-room")), arr("Radarr", library, plain, onDisk), arr("Sonarr", library, plain, onDisk), listen(() => ({}))]);
  const all = { qbittorrent, tin, lamp, radarr, sonarr, home };
  return { ...Object.fromEntries(Object.entries(all).map(([name, { url }]) => [name, url])), close: () => Object.values(all).forEach((one) => one.close()) };
}
