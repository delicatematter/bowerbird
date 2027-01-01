// Runs the built app on the demo library (docs/demo-library.md) and takes its pictures.
//   node docs/previews/run.mjs [--only library,wants] [--out <folder>] [--scales 2,3] [--app <binary>]
// Without --only: those of the README and the site, whose web copies go to docs/previews/pictures/. The rest goes to --out.
// Needs Chrome, `pnpm -C ui install && pnpm -C ui build`, then `cargo build`.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { startApp, writeConfig } from "../demo/app.mjs";
import { openChrome } from "../demo/chrome.mjs";
import { MEDIA_PATHS, POSTERS } from "../demo/library.mjs";
import { POSTERS_URL, configOf, seed } from "../demo/seed.mjs";
import { LEFT_OUT, SHOTS, ready } from "./shots.mjs";
import { LACKING, startStandIns } from "./standins.mjs";

const repo = join(import.meta.dirname, "../..");
const { values: given } = parseArgs({ options: { out: { type: "string", default: join(repo, "target/previews") }, only: { type: "string" }, scales: { type: "string", default: "2,3" }, app: { type: "string", default: join(repo, "target/debug/bowerbird") } } });
const out = resolve(given.out);
const only = given.only?.split(",");
const shots = SHOTS.filter(({ name, published }) => (only ? only.includes(name) : published));
const scales = given.scales.split(",").map(Number);
const WIDTH = 1512;

const work = mkdtempSync(join(tmpdir(), "bowerbird-previews-app-"));
const running = [];
// Stopped by hand, it still ends what it started and leaves nothing behind.
for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => process.exit(1));
process.once("exit", () => rmSync(work, { recursive: true, force: true }));
let chrome;
try {
  mkdirSync(out, { recursive: true });
  chrome = await openChrome();

  /** The web copy: a thin line and clear round corners, so it stands on a light page and on a dark one. */
  async function framed(png, { width, height }, bar) {
    const top = bar ? 40 : 0;
    const page = await chrome.page({ width: Math.ceil(width) + 2, height: Math.ceil(height) + top + 2, scale: 2 });
    const dots = [18, 38, 58].map((x) => `<circle cx="${x}" cy="20" r="6" fill="#464646"/>`).join("");
    await page.clear();
    await page.run(`document.body.style.margin = 0; document.body.innerHTML = '<div style="width:${width}px;border:1px solid #464646;border-radius:10px;overflow:hidden;background:#1b1b1b">${bar ? `<svg style="display:block" width="${width}" height="40">${dots}</svg>` : ""}<img style="display:block;width:${width}px;height:${height}px" src="data:image/png;base64,${png.toString("base64")}"></div>'; document.images[0].decode()`);
    const shot = await page.shot("webp", undefined, 90);
    await page.close();
    return shot;
  }

  /** An app in `mode`: `setup` is a new install and `scan` one whose files are on disk, the others hold the demo library. */
  async function start(mode) {
    const fresh = mode === "setup" || mode === "scan";
    const folder = join(work, mode);
    const media = join(folder, "media");
    const others = await startStandIns(media, { only: mode === "shadow" ? LACKING : undefined, plain: mode === "setup", onDisk: mode === "scan" });
    running.push(others);
    for (const name of ["films", "shows", "downloads", ...(mode === "scan" ? MEDIA_PATHS.map(({ id }) => `downloads/${id}`) : [])]) mkdirSync(join(media, name), { recursive: true });
    if (!fresh) {
      const first = await startApp(resolve(given.app), folder);
      if (mode === "shadow") {
        const values = Object.fromEntries(["radarr", "sonarr"].flatMap((app) => [[`compare.${app}.url`, others[app]], [`compare.${app}.api_key`, `compare.${app}.api_key`]]));
        await first.call("settings_save", { values, secrets: { "compare.radarr.api_key": "a-made-up-demo-key", "compare.sonarr.api_key": "a-made-up-demo-key" } });
      }
      await first.stop();
      const tracker = (name, url, more) => ({ name, url, adapter: "torznab", ...more });
      writeConfig(folder, "library", { library: configOf(media) });
      writeConfig(folder, "trackers", { trackers: { "tin-harbour": tracker("Tin Harbour", others.tin), "lamp-room": tracker("The Lamp Room", others.lamp) } });
    }
    const titles = fresh ? [] : seed(join(folder, "config/bowerbird.db"), media, mode === "shadow" ? LACKING : {});
    const app = await startApp(resolve(given.app), folder, fresh ? undefined : { server: { mode }, qbittorrent: { url: others.qbittorrent }, ...(mode === "shadow" && { compare: Object.fromEntries(["radarr", "sonarr"].map((app) => [app, { url: others[app], api_key: `compare.${app}.api_key` }])) }) });
    running.push({ close: app.stop });
    // What a page says of this machine is said of a server instead.
    const said = [[media, "/media"], [others.qbittorrent, "http://qbittorrent:8080"], [others.radarr, "http://radarr:7878"], [others.sonarr, "http://sonarr:8989"], [others.tin, "https://tin-harbour.example"], [others.lamp, "https://lamp-room.example"], [others.home, "https://home.example"]];
    const answer = async ({ request, responseStatusCode }, bodyOf) => {
      if (request.url.startsWith(POSTERS_URL)) return { type: "image/webp", body: readFileSync(join(POSTERS, request.url.slice(POSTERS_URL.length))) };
      if (responseStatusCode === undefined) {
        // What a page sends names them the same way, so it is turned back.
        const sent = request.url.includes("/api/") && request.postData;
        return sent ? { postData: said.reduce((all, [to, from]) => all.replaceAll(from, to), sent) } : undefined;
      }
      const { body, base64Encoded } = await bodyOf();
      const text = said.reduce((all, [from, to]) => all.replaceAll(from, to), Buffer.from(body, base64Encoded ? "base64" : "utf8").toString("utf8"));
      return { status: responseStatusCode, type: "application/json", body: text };
    };
    return { ...app, others, titles, answer, media };
  }

  for (const mode of ["active", "shadow", "setup", "scan"]) {
    const mine = shots.filter((shot) => (shot.mode ?? "active") === mode);
    if (!mine.length) continue;
    const app = await start(mode);
    await ready[mode]?.(app);
    for (const shot of mine) {
      // A part of a page is drawn larger, so every picture is as wide.
      const width = shot.width ?? WIDTH;
      for (const scale of scales) {
        const page = await chrome.page({ width: WIDTH, height: shot.height ?? 982, scale: (scale * WIDTH) / width, answer: app.answer });
        await page.on("Page.addScriptToEvaluateOnNewDocument", { source: `localStorage.setItem("bowerbird.session", ${JSON.stringify(app.session)})` });
        await page.go(app.url + (typeof shot.path === "function" ? shot.path(app) : shot.path));
        await shot.prepare?.(page, app).catch(async (error) => {
          writeFileSync(join(out, "failed.png"), await page.shot("png"));
          throw error;
        });
        // The app's content policy refuses a <style>.
        await page.run(`{ const sheet = new CSSStyleSheet(); sheet.replaceSync(${JSON.stringify(LEFT_OUT)}); document.adoptedStyleSheets.push(sheet); }`);
        await page.until("document.fonts.status === 'loaded' && [...document.images].every((one) => one.complete && one.naturalWidth || one.loading === 'lazy' && one.getBoundingClientRect().top > innerHeight)", "the posters");
        await new Promise((next) => setTimeout(next, 700));
        const kept = () => page.run(`(${shot.clip})()`);
        let clip = { x: 0, y: 0, width: WIDTH, height: shot.height };
        if (shot.clip) {
          // A list draws only the rows in the window, so the window grows to all that is kept.
          clip = await kept();
          await page.resize(Math.max(982, Math.ceil(clip.y + clip.height)));
          await new Promise((next) => setTimeout(next, 700));
          clip = await kept();
        }
        const png = await page.shot("png", clip);
        writeFileSync(join(out, `${shot.name}@${scale}x.png`), png);
        if (scale === 2) {
          const size = { width: WIDTH, height: Math.round((clip.height * WIDTH) / width) };
          writeFileSync(join(shot.published ? join(import.meta.dirname, "pictures") : out, `${shot.name}.webp`), await framed(png, size, shot.window));
        }
        console.log(`${shot.name}@${scale}x ${WIDTH * scale} x ${Math.round((clip.height * scale * WIDTH) / width)}`);
        await page.close();
      }
    }
  }
} finally {
  for (const one of running.reverse()) await one.close();
  await chrome?.close();
  rmSync(work, { recursive: true, force: true });
}
