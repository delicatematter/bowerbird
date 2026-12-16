// A page test's drawn markup laid out in headless Chrome with style.css. Tests skip where Chrome
// is missing: the self-hosted runner has none.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { CHROME as MAC_CHROME } from "./overflow.mjs";

export const CHROME = process.env.CHROME ?? MAC_CHROME;

/** For `test(…, { skip })`: why the test cannot run here, if it cannot. */
export const noChrome = !existsSync(CHROME) && `no Chrome at ${CHROME}`;

/**
 * What `expression` returns, evaluated in a frame `width` by `height` px that holds `body` in a
 * `main`, or as the whole body when `whole`. A frame, since Chrome's window is never narrower
 * than 500 px; the answer rides in the title. `colorOff` draws in forced colors.
 */
export function measure<T>(
  body: string,
  width: number,
  expression: string,
  options: { height?: number; whole?: boolean; colorOff?: boolean } = {},
): T {
  const { height = 900, whole = false, colorOff = false } = options;
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-frame-"));
  try {
    const style = new URL("../src/style.css", import.meta.url).href;
    writeFileSync(
      join(dir, "frame.html"),
      `<!doctype html><html><head><link rel="stylesheet" href="${style}"></head><body>${whole ? body : `<main>${body}</main>`}</body></html>`,
    );
    const measuring = JSON.stringify(expression).replaceAll('"', "&quot;");
    writeFileSync(
      join(dir, "page.html"),
      `<!doctype html><html><head><title></title></head><body><iframe src="frame.html" style="width:${width}px;height:${height}px;border:0"
onload="document.title = encodeURIComponent(JSON.stringify(this.contentWindow.eval(${measuring})))"></iframe></body></html>`,
    );
    const chrome = spawnSync(
      CHROME,
      [
        "--headless=new",
        "--hide-scrollbars",
        "--no-first-run",
        "--allow-file-access-from-files",
        ...(colorOff ? ["--force-high-contrast"] : []),
        `--user-data-dir=${join(dir, "profile")}`,
        "--dump-dom",
        pathToFileURL(join(dir, "page.html")).href,
      ],
      { encoding: "utf8", timeout: 15_000 },
    );
    const said = /<title>([^<]*)<\/title>/.exec(chrome.stdout)?.[1];
    if (!said) throw new Error(`Chrome measured nothing: ${chrome.stderr}`);
    return JSON.parse(decodeURIComponent(said)) as T;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
