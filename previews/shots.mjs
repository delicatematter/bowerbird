// The pictures: which page, what is pressed first, and which part of it is kept.
import { LACKING } from "./standins.mjs";

const wait = () => new Promise((next) => setTimeout(next, 1000));
const titled = (name) => ({ titles }) => `/titles/${titles.find((title) => title.name === name).id}`;

/** From the top of the page to `below` px under the last thing on it. */
const page = (below = 40) => `() => { const main = document.querySelector("main"); let end = 0; for (const one of main.querySelectorAll("*")) { const box = one.getBoundingClientRect(); if (box.width && box.height && one.childElementCount === 0) end = Math.max(end, box.bottom + scrollY); } return { x: 0, y: 0, width: innerWidth, height: Math.ceil(end) + ${below} }; }`;
/** The pictures beside the Library's are all as high, for their width. It ends each between two rows. */
const HIGH = 697 / 1512;
/** From `top` down: the header is left out, because it repeats on every page. */
const from = (top) => `() => ({ x: 0, y: ${top}, width: 1512, height: ${1512 * HIGH} })`;
/** The width of a page of Settings without its menu. */
const SETTINGS = 1214;
/** From the heading `word` down, without the menu of Settings. */
const heading = (word) => `() => { const { left, top } = [...document.querySelectorAll("main h1, main h2")].find((one) => one.textContent.startsWith("${word}")).parentElement.getBoundingClientRect(); return { x: left - 28, y: top + scrollY - 28, width: ${SETTINGS}, height: ${SETTINGS * HIGH} }; }`;

/** What must have happened in an app before its pictures. */
export const ready = {
  async active({ call, titles }) {
    // Searched one a minute by itself; asked for, at once. Wants shows the last one searched first.
    for (const { id, state } of titles.toReversed()) if (state === "downloading" || state === "wanted") await call("title_search", { title_id: id });
    const wanted = titles.filter(({ state }) => state === "downloading").length;
    let items = [];
    for (let i = 0; i < 90; i++, await wait()) {
      ({ items } = await call("download_list"));
      if (items.length === wanted && items.every((one) => JSON.stringify(one).includes("bytes_per_second\":"))) return;
    }
    throw new Error(`the downloads did not start: ${JSON.stringify(items).slice(0, 2000)}`);
  },
  async shadow({ call, titles }) {
    for (const { id, name } of titles) if (LACKING[name]) await call("title_search", { title_id: id });
    let list;
    for (let i = 0; i < 480; i++, await wait()) {
      list = await call("compare_list").catch(() => undefined);
      if (list?.items.length >= Object.keys(LACKING).length && list.items.every((row) => row.bowerbird.lines.length)) return;
    }
    throw new Error(`Compare did not fill: ${JSON.stringify(list?.items.map(({ name, theirs, bowerbird }) => [name, theirs.lines.length, bowerbird.lines.length, bowerbird.nothing]))}`);
  },
};

const type = (field, text) => `(() => { const box = document.querySelector('${field}'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(box, ${JSON.stringify(text)}); box.dispatchEvent(new Event("input", { bubbles: true })); })()`;
const press = (word) => `[...document.querySelectorAll("button")].find((one) => one.textContent.trim() === "${word}").click()`;

async function connect(on) {
  await on.until(`!!document.querySelector('[aria-label="Radarr url"]')`, "the Import step");
  for (const [name, port] of [["Radarr", 7878], ["Sonarr", 8989]]) {
    await on.run(type(`[aria-label="${name} url"]`, `http://${name.toLowerCase()}:${port}`));
    await on.run(type(`[aria-label="${name} api_key"]`, "a-made-up-demo-key"));
  }
  await on.run(press("Connect"));
  await on.until(`document.querySelectorAll(".import-step table").length === 2`, "what Radarr and Sonarr hold");
  await on.run("document.activeElement.blur()");
}

/** The pictures leave these out: an entry of the header, and a column of the Media paths. */
export const LEFT_OUT = 'header a[href="/downloads"], .media-paths :is(col, th, td):nth-child(4) { display: none; }';

export const SHOTS = [
  { name: "library", published: true, path: "/", height: 1006, window: true },
  { name: "organize", published: true, path: "/?organize", clip: from(120) },
  { name: "profiles", published: true, path: "/settings/tuner", width: SETTINGS, clip: heading("Profiles") },
  { name: "title", published: true, path: titled("Tidewatch County"), clip: from(110) },
  { name: "media-paths", published: true, path: "/settings/storage", width: SETTINGS, clip: heading("Storage") },
  { name: "wants", path: "/wants", clip: page() },
  { name: "activity", path: "/activity", clip: page() },
  { name: "compare", mode: "shadow", path: "/compare", clip: page() },
  { name: "setup-import", mode: "setup", path: "/start?step=import", prepare: connect, clip: page() },
  // The last: it brings the Titles in.
  { name: "setup-media-paths", mode: "setup", path: "/start?step=paths", clip: page(), prepare: async (on) => {
    const step = (name) => on.until(`location.search.includes("${name}")`, `the step ${name}`);
    await on.until("!!document.querySelector('.onboarding')", "setup");
    if (!(await on.run("location.search.includes('paths')"))) {
      await connect(on);
      await on.run(press("Next"));
      await step("client");
      await on.until(`!!document.querySelector('input[placeholder="http://qbittorrent:8080"]')`, "the client step");
      await on.run(type('input[placeholder="http://qbittorrent:8080"]', "http://qbittorrent:8080"));
      await on.run(press("Connect"));
      await on.until(`![...document.querySelectorAll("button")].find((one) => one.textContent.trim() === "Next").disabled`, "the client to answer");
      await on.run(press("Next"));
      await step("paths");
    }
    await on.until("!!document.querySelector('.paths-step table')", "the Media paths");
    await on.run("document.activeElement.blur()");
  } },
];
