// A page test's drawn markup laid out in headless Chrome with style.css. Tests skip where Chrome
// is missing: the self-hosted runner has none.
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { BROWSER_ENV, type Browser, CHROME, cdp, startChrome } from "./chrome.ts";

export { CHROME };

/** For `test(…, { skip })`: why the test cannot run here, if it cannot. */
export const noChrome = !existsSync(CHROME) && `no Chrome at ${CHROME}`;

/**
 * `body` in a frame `width` by `height` px, in a `main` or as the whole body when `whole`, and the
 * `expression` to evaluate in it. A frame, since Chrome's window is never narrower than 500 px.
 * `body` goes in only once the fonts are in.
 */
type Frame = { body: string; width: number; expression: string; height?: number; whole?: boolean };

/** One frame's answer; see `measureAll`, which also takes `colorOff`. */
export async function measure<T>(
  body: string,
  width: number,
  expression: string,
  options: { height?: number; whole?: boolean; colorOff?: boolean } = {},
): Promise<T> {
  const { colorOff, ...frame } = options;
  return (await measureAll<[T]>([{ body, width, expression, ...frame }], { colorOff }))[0];
}

let own: Promise<Browser> | undefined;

/** The run's Chrome (#2805); a file run alone starts one for itself and closes it as it ends. */
async function browser(): Promise<string> {
  const shared = process.env[BROWSER_ENV];
  if (shared) return shared;
  own ??= startChrome().then((started) => {
    process.once("beforeExit", () => started.stop());
    return started;
  });
  return (await own).ws;
}

/**
 * What each frame's `expression` returns; `colorOff` draws in forced colors. All frames share one
 * tab, in a browser context of its own so parallel files share no page or font state.
 */
export async function measureAll<T extends unknown[]>(frames: Frame[], { colorOff = false }: { colorOff?: boolean } = {}): Promise<T> {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-frame-"));
  try {
    const style = new URL("../src/style.css", import.meta.url).href;
    frames.forEach(({ body, whole = false }, at) =>
      writeFileSync(
        join(dir, `frame-${at}.html`),
        `<!doctype html><html><head><link rel="stylesheet" href="${style}"><template>${whole ? body : `<main>${body}</main>`}</template></head><body></body></html>`,
      ),
    );
    const iframes = frames
      .map(({ width, height = 900 }, at) => `<iframe src="frame-${at}.html" style="display:block;width:${width}px;height:${height}px;border:0" onload="loaded(${at}, this)"></iframe>`)
      .join("\n");
    // #2299: Chrome asks for a font at the first layout that uses it, often after the load event,
    // so a measure read the fallback font. Each frame's markup waits until every font is in.
    writeFileSync(
      join(dir, "page.html"),
      `<!doctype html><html><head><script>
const EXPRESSIONS = ${JSON.stringify(frames.map(({ expression }) => expression)).replaceAll("<", "\\u003c")};
const seen = [];
let left = EXPRESSIONS.length;
let finish;
window.measured = new Promise((done) => (finish = done));
async function measure(at, frame) {
  const page = frame.contentDocument;
  const markup = page.querySelector("template").content;
  const unloaded = () => [...page.fonts].filter((face) => face.status !== "loaded");
  // A style update can swap in fresh, unloaded faces after the first ones load. Three rounds
  // is a cap, not a guess: a face still unloaded after them fails by name below.
  for (let round = 0; round < 3 && unloaded().length; round++) await Promise.all(unloaded().map((face) => face.load().catch(() => {})));
  page.body.append(markup);
  page.body.getBoundingClientRect();
  const missing = unloaded().map((face) => face.family);
  if (missing.length) return { unloaded: missing };
  return { value: frame.contentWindow.eval(EXPRESSIONS[at]) };
}
async function loaded(at, frame) {
  seen[at] = await measure(at, frame).catch((error) => ({ failed: String(error) }));
  if (--left === 0) finish(JSON.stringify(seen));
}
</script></head><body>${iframes}</body></html>`,
    );
    const said = await cdp({ ws: await browser(), url: pathToFileURL(join(dir, "page.html")).href, colorOff });
    const seen = JSON.parse(said) as ({ value: unknown } | { unloaded: string[] } | { failed: string })[];
    return seen.map((one) => {
      if ("unloaded" in one) throw new Error(`Chrome measured without these fonts: ${one.unloaded.join(", ")}`);
      if ("failed" in one) throw new Error(`Chrome could not measure: ${one.failed}`);
      return one.value;
    }) as T;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
