// A page test's drawn markup laid out in headless Chrome with style.css. Tests skip where Chrome
// is missing: the self-hosted runner has none.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { LIMITS } from "./limits.ts";
import { CHROME as MAC_CHROME } from "./overflow.mjs";

export const CHROME = process.env.CHROME ?? MAC_CHROME;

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

/**
 * What each frame's `expression` returns, riding in the title; `colorOff` draws in forced colors.
 * One Chrome start for them all (#2299): a start takes from one to over ten seconds
 * on a busy machine, so a test that started one per measure ran past its time limit.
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
    // so a measure read the fallback font. Each frame's markup waits until every font is in;
    // virtual time holds the dump until the waiting is done.
    writeFileSync(
      join(dir, "page.html"),
      `<!doctype html><html><head><title></title><script>
const EXPRESSIONS = ${JSON.stringify(frames.map(({ expression }) => expression)).replaceAll("<", "\\u003c")};
const seen = [];
let left = EXPRESSIONS.length;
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
  if (--left === 0) document.title = encodeURIComponent(JSON.stringify(seen));
}
</script></head><body>${iframes}</body></html>`,
    );
    const chrome = await dump([
      "--headless=new",
      "--hide-scrollbars",
      "--no-first-run",
      "--allow-file-access-from-files",
      ...(colorOff ? ["--force-high-contrast"] : []),
      `--user-data-dir=${join(dir, "profile")}`,
      "--virtual-time-budget=60000",
      "--dump-dom",
      pathToFileURL(join(dir, "page.html")).href,
    ]);
    const said = /<title>([^<]*)<\/title>/.exec(chrome.stdout)?.[1];
    if (!said) throw new Error(`Chrome measured nothing: ${chrome.stderr}`);
    const seen = JSON.parse(decodeURIComponent(said)) as ({ value: unknown } | { unloaded: string[] } | { failed: string })[];
    return seen.map((one) => {
      if ("unloaded" in one) throw new Error(`Chrome measured without these fonts: ${one.unloaded.join(", ")}`);
      if ("failed" in one) throw new Error(`Chrome could not measure: ${one.failed}`);
      return one.value;
    }) as T;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/**
 * Stdin is a pipe from the test process, so it closes however that process ends, SIGKILL included,
 * and the sh then kills its whole group (#2341). Chrome inherits the pipe but never reads it.
 * Not detached, `kill 0` would hit the runner.
 */
const GROUP = 'exec 3<&0; { read -r _ <&3; kill -s KILL 0; } & "$0" "$@"; kill -s KILL 0';

/**
 * Chrome's `--dump-dom` output. Chrome's process group is killed once the page is whole (#2334): on a busy machine
 * its teardown took 3 to 10 s more, enough to put a one-measure test past its limit. Resolves once
 * every Chrome process has let go of the output, so the profile can be removed.
 */
function dump(args: string[]): Promise<{ stdout: string; stderr: string }> {
  return new Promise((resolve, reject) => {
    const chrome = spawn("/bin/sh", ["-c", GROUP, CHROME, ...args], { detached: true, stdio: ["pipe", "pipe", "pipe"] });
    const stop = () => chrome.stdin.end();
    const out = { stdout: "", stderr: "" };
    // The test's own timeout fires first; this only reaps a Chrome still running after it.
    const late = setTimeout(stop, LIMITS.testMs);
    chrome.stdout.setEncoding("utf8").on("data", (chunk: string) => {
      out.stdout += chunk;
      // The first `</html>` is the page's end: frames load from files and the script escapes `<`.
      if (out.stdout.includes("</html>")) stop();
    });
    chrome.stderr.setEncoding("utf8").on("data", (chunk: string) => (out.stderr += chunk));
    chrome.on("error", reject);
    chrome.on("close", () => {
      clearTimeout(late);
      resolve(out);
    });
  });
}
