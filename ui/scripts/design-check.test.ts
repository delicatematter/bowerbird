// design-check: the rules of docs/design-language.md that the source files prove.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

/** Rule 42: each top-level name homed on two pages, with the reason a person using them would give. */
const SPLITS: Record<string, string> = {
  auth: "The DNS name and Let's Encrypt (auth.public_url, auth.lets_encrypt) are the server's address, so they sit under Advanced (#2681).",
  engine: "engine names no thing on a page: Storage holds what happens to files, the Tuner how Releases rank.",
};

function splitNames(homes: Record<string, { settings: string[] }>): Record<string, string[]> {
  const pages = new Map<string, Set<string>>();
  for (const [page, home] of Object.entries(homes)) {
    for (const prefix of home.settings) {
      const name = prefix.split(".")[0];
      pages.set(name, (pages.get(name) ?? new Set()).add(page));
    }
  }
  return Object.fromEntries([...pages].filter(([, on]) => on.size > 1).map(([name, on]) => [name, [...on].sort()]));
}

test("design-check: rule 42, the settings of one top-level name sit on one page unless SPLITS gives the reason", () => {
  assert.deepEqual(splitNames({ metadata: { settings: ["tmdb"] }, advanced: { settings: ["tmdb.rate_limit", "serve"] } }), { tmdb: ["advanced", "metadata"] });
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8")) as Record<string, { settings: string[] }>;
  assert.deepEqual(Object.keys(splitNames(homes)).sort(), Object.keys(SPLITS).sort(), "docs/design-language.md rule 42");
});
