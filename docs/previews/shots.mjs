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
/** From `above` px over the heading `word` down, without the menu of Settings. */
const heading = (word, above = 28) => `() => { const { left, top } = [...document.querySelectorAll("main h1, main h2")].find((one) => one.textContent.startsWith("${word}")).parentElement.getBoundingClientRect(); return { x: left - 28, y: top + scrollY - ${above}, width: ${SETTINGS}, height: ${SETTINGS * HIGH} }; }`;

/** The Automations a person made, by id, with the URL that takes their webhooks. */
const automationsOf = (home) => ({
  classics: { name: "Classics", triggers: ["title.metadata_refreshed"], description: "Puts them on one shelf", form: { conditions: [{ fact: "kind", test: "is", values: ["film"] }, { fact: "year", test: "to", values: ["1969"] }], add: ["classic"] } },
  "now-downloading": { name: "Now downloading", triggers: ["title.download_started"], description: "Shows it on the hall screen", form: { webhook: true }, webhook: { url: `${home}/hall-screen` } },
  "stalled-downloads": { name: "Stalled downloads", triggers: ["title.download_stalled"], form: { webhook: true }, webhook: { url: `${home}/stalled` } },
  "movie-night": { name: "Movie night", triggers: ["title.placed"], description: "Blinks the living room lamp", form: { conditions: [{ fact: "kind", test: "is", values: ["film"] }], webhook: true }, webhook: { url: `${home}/lamp` } },
  "new-shows": { name: "New shows", triggers: ["title.requested"], form: { conditions: [{ fact: "kind", test: "is", values: ["show"] }], webhook: true }, webhook: { url: `${home}/shows` } },
});

/** Puts them after the first of the ten that come with Bowerbird. */
async function automate({ call, others }) {
  const { kinds } = await call("config_list", { kind: "automation" });
  const made = Object.entries(automationsOf(others.home)).map(([id, item], at) => ({ kind: "automation", id, item: { ...item, priority: at + 2 } }));
  const moved = kinds[0].items.filter(({ item }) => item.priority > 1).map(({ id, item }) => ({ kind: "automation", id, item: { ...item, priority: item.priority + made.length }, was: item }));
  const { errors } = await call("settings_save", { config: [...made, ...moved] });
  if (errors?.length) throw new Error(`the Automations were refused: ${JSON.stringify(errors)}`);
}

/** What must have happened in an app before its pictures. */
export const ready = {
  async active({ call, others, titles }) {
    await automate({ call, others });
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

/** Leaves out what stands between the Tuner's head and its Profiles, so one picture shows both. */
async function headOverProfiles(on) {
  const first = `[...document.querySelectorAll(".tuner-fields > *")].findIndex((one) => one.textContent.startsWith("Profiles"))`;
  await on.until(`${first} > 0`, "the Profiles");
  await on.run(`{ const first = ${first}; [...document.querySelectorAll(".tuner-fields > *")].slice(0, first).forEach((one) => one.style.setProperty("display", "none")); }`);
}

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

/** Starts the import from Radarr and Sonarr, and stops the shows about half way. */
async function importing(on, { others }) {
  await on.until(`!!document.querySelector('[aria-label="Radarr url"]')`, "the Import step");
  if (!(await on.run(`!!document.querySelector(".import-step .reels")`))) {
    others.hold();
    await connect(on);
    await on.run(press("Next"));
  }
  await on.until(`document.querySelectorAll(".import-step .reels").length === 2 && !/^(\\d+) of \\1$|^0 of/.test([...document.querySelectorAll(".import-step .progress .figure")].at(-1).textContent)`, "the import to be under way");
}

/** The same step once all of it is in. */
async function imported(on, app) {
  await on.until(`!!document.querySelector(".import-step")`, "the Import step");
  if ((await app.call("import_get")).started_at === null) await importing(on, app);
  app.others.release();
  while ((await app.call("import_get")).running) await wait();
  await on.go(`${app.url}/start?step=import`);
  await on.until(`document.querySelectorAll(".import-step table").length === 2 && !document.querySelector(".import-step .reels")`, "the import to end");
  await on.run("document.activeElement.blur()");
}

/** The pictures leave these out: an entry of the header, and a column of the Media paths. */
export const LEFT_OUT = 'header a[href="/downloads"], .media-paths :is(col, th, td):nth-child(4) { display: none; }';

export const SHOTS = [
  { name: "library", published: true, path: "/", height: 1006, window: true },
  { name: "organize", published: true, path: "/?organize", clip: from(120) },
  { name: "profiles", published: true, path: "/settings/tuner", width: SETTINGS, prepare: headOverProfiles, clip: heading("Tuner", 12) },
  { name: "title", published: true, path: titled("Tidewatch County"), clip: from(110) },
  { name: "media-paths", published: true, path: "/settings/storage", width: SETTINGS, clip: heading("Storage") },
  { name: "automations", published: true, path: "/settings/automations", width: SETTINGS, clip: heading("Automations") },
  { name: "wants", path: "/wants", clip: page() },
  { name: "activity", path: "/activity", clip: page() },
  { name: "compare", mode: "shadow", path: "/compare", clip: page() },
  { name: "setup-import", mode: "setup", path: "/start?step=import", prepare: connect, clip: page() },
  { name: "import", published: true, mode: "setup", path: "/start?step=import", prepare: importing, clip: from(120) },
  { name: "setup-imported", mode: "setup", path: "/start?step=import", prepare: imported, clip: page() },
  { name: "setup-media-paths", mode: "setup", path: "/start?step=paths", clip: page(), prepare: async (on, { others }) => {
    const step = (name) => on.until(`location.search.includes("${name}")`, `the step ${name}`);
    others.release();
    await on.until("!!document.querySelector('.onboarding') && location.search.includes('step')", "setup");
    if (await on.run("location.search.includes('import')")) {
      await connect(on);
      await on.run(press("Next"));
      await step("client");
    }
    if (await on.run("location.search.includes('client')")) {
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
